//! Modo burbuja: Nativo queda en la bandeja del sistema (junto al reloj). Con un
//! atajo de teclado global o con el menú del ícono se toma una captura (una parte
//! de la pantalla o la pantalla completa), el asistente la responde en la ventana
//! principal (aunque esté oculta) y la respuesta sale en una burbuja pequeña,
//! sin sonido y sin abrir la ventana de Nativo.

use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

const TRAY: &str = "nativo-burbuja";

#[derive(Default)]
pub struct Burbuja {
    pub activa: AtomicBool,
    region: AtomicBool,
    capturando: AtomicBool,
    atajo: Mutex<Option<Shortcut>>,
    /// Lo último que se mostró en la burbuja (la ventana lo pide al abrir).
    estado: Mutex<Value>,
}

/// La burbuja: ventana pequeña, sin bordes y encima de todo, junto al reloj.
fn ventana(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(w) = app.get_webview_window("burbuja") {
        return Ok(w);
    }
    let (ancho, alto) = (360.0, 240.0);
    let mut b = WebviewWindowBuilder::new(app, "burbuja", WebviewUrl::App("index.html".into()))
        .title("Nativo")
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .visible(false)
        .inner_size(ancho, alto);
    if let Ok(Some(m)) = app.primary_monitor() {
        let esc = m.scale_factor();
        let (w, h) = (m.size().width as f64 / esc, m.size().height as f64 / esc);
        b = b.position((w - ancho - 16.0).max(0.0), (h - alto - 64.0).max(0.0));
    }
    b.build().map_err(|e| e.to_string())
}

fn mostrar_burbuja(app: &AppHandle) {
    if let Ok(w) = ventana(app) {
        let _ = w.show();
        let _ = w.set_always_on_top(true);
        // junto al reloj del monitor principal (por si cambió la pantalla)
        if let Ok(Some(m)) = app.primary_monitor() {
            let esc = m.scale_factor();
            if let Ok(sz) = w.outer_size() {
                let (ww, hh) = (sz.width as f64 / esc, sz.height as f64 / esc);
                let (mw, mh) = (m.size().width as f64 / esc, m.size().height as f64 / esc);
                let _ = w.set_position(LogicalPosition::new((mw - ww - 16.0).max(0.0), (mh - hh - 64.0).max(0.0)));
            }
        }
    }
}

fn poner_estado(app: &AppHandle, v: Value) {
    if let Some(b) = app.try_state::<Burbuja>() {
        *b.estado.lock().unwrap() = v.clone();
    }
    let _ = app.emit_to("burbuja", "burbuja-texto", v);
}

/// Toma la captura y se la pasa al asistente (en la ventana principal).
pub fn capturar(app: &AppHandle) {
    let Some(st) = app.try_state::<Burbuja>() else { return };
    if st.capturando.swap(true, Ordering::SeqCst) {
        return;
    }
    let region = st.region.load(Ordering::SeqCst);
    let app = app.clone();
    std::thread::spawn(move || {
        // la burbuja no debe salir en la captura
        if let Some(w) = app.get_webview_window("burbuja") {
            let _ = w.hide();
        }
        let r = captura(region);
        if let Some(st) = app.try_state::<Burbuja>() {
            st.capturando.store(false, Ordering::SeqCst);
        }
        match r {
            Ok(Some(png)) => {
                poner_estado(&app, json!({"fase": "pensando", "texto": "", "listo": false}));
                mostrar_burbuja(&app);
                let _ = app.emit_to("main", "burbuja-captura", json!({"png": png}));
            }
            Ok(None) => {} // la persona canceló el recorte
            Err(e) => {
                poner_estado(&app, json!({"fase": "error", "texto": e, "listo": true}));
                mostrar_burbuja(&app);
            }
        }
    });
}

fn b64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        o.push(T[(n >> 18) as usize & 63] as char);
        o.push(T[(n >> 12) as usize & 63] as char);
        o.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        o.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    o
}

#[cfg(windows)]
const GUION_WIN: &str = r#"param([string]$Salida, [string]$Modo)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class NativoPortapapeles {
  [DllImport("user32.dll")] public static extern uint GetClipboardSequenceNumber();
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
if ($Modo -eq "region") {
  $n = [NativoPortapapeles]::GetClipboardSequenceNumber()
  Start-Process "ms-screenclip:"
  for ($i = 0; $i -lt 900; $i++) {
    Start-Sleep -Milliseconds 100
    if ([NativoPortapapeles]::GetClipboardSequenceNumber() -ne $n) {
      Start-Sleep -Milliseconds 150
      $img = [System.Windows.Forms.Clipboard]::GetImage()
      if ($img) { $img.Save($Salida, [System.Drawing.Imaging.ImageFormat]::Png); "OK"; exit }
      $n = [NativoPortapapeles]::GetClipboardSequenceNumber()
    }
  }
  "CANCELADO"
} else {
  [NativoPortapapeles]::SetProcessDPIAware() | Out-Null
  $s = [System.Windows.Forms.Screen]::FromPoint([System.Windows.Forms.Cursor]::Position).Bounds
  $bmp = New-Object System.Drawing.Bitmap $s.Width, $s.Height
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($s.Location, [System.Drawing.Point]::Empty, $s.Size)
  $bmp.Save($Salida, [System.Drawing.Imaging.ImageFormat]::Png)
  "OK"
}
"#;

/// PNG en base64; None si la persona canceló el recorte.
fn captura(region: bool) -> Result<Option<String>, String> {
    let dir = std::env::temp_dir().join(format!("nativo-captura-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let png = dir.join("captura.png");
    let _ = std::fs::remove_file(&png);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let guion = dir.join("captura.ps1");
        let mut g = vec![0xEF, 0xBB, 0xBF];
        g.extend_from_slice(GUION_WIN.as_bytes());
        std::fs::write(&guion, g).map_err(|e| e.to_string())?;
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-STA", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&guion)
            .arg("-Salida")
            .arg(&png)
            .arg("-Modo")
            .arg(if region { "region" } else { "pantalla" })
            .creation_flags(0x0800_0000)
            .output()
            .map_err(|e| format!("no se pudo tomar la captura: {e}"))?;
        let txt = String::from_utf8_lossy(&out.stdout);
        if txt.contains("CANCELADO") {
            return Ok(None);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let mut c = std::process::Command::new("screencapture");
        c.arg("-x");
        if region {
            c.arg("-i");
        }
        let _ = c.arg(&png).status().map_err(|e| format!("no se pudo tomar la captura: {e}"))?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let p = png.to_string_lossy().to_string();
        let intentos: Vec<Vec<String>> = if region {
            vec![vec!["gnome-screenshot".into(), "-a".into(), "-f".into(), p.clone()], vec!["spectacle".into(), "-b".into(), "-n".into(), "-r".into(), "-o".into(), p.clone()], vec!["scrot".into(), "-s".into(), p.clone()]]
        } else {
            vec![vec!["gnome-screenshot".into(), "-f".into(), p.clone()], vec!["spectacle".into(), "-b".into(), "-n".into(), "-f".into(), "-o".into(), p.clone()], vec!["grim".into(), p.clone()], vec!["scrot".into(), p.clone()], vec!["import".into(), "-window".into(), "root".into(), p.clone()]]
        };
        for a in intentos {
            if std::process::Command::new(&a[0]).args(&a[1..]).status().map(|s| s.success()).unwrap_or(false) && png.is_file() {
                break;
            }
        }
    }
    match std::fs::read(&png) {
        Ok(b) if !b.is_empty() => {
            let _ = std::fs::remove_dir_all(&dir);
            Ok(Some(b64(&b)))
        }
        _ => {
            let _ = std::fs::remove_dir_all(&dir);
            if region {
                Ok(None)
            } else {
                Err("No se pudo tomar la captura de pantalla.".into())
            }
        }
    }
}

fn abrir_principal(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn bandeja(app: &AppHandle) -> Result<(), String> {
    if app.tray_by_id(TRAY).is_some() {
        return Ok(());
    }
    let cap = MenuItem::with_id(app, "capturar", "Capturar y preguntar", true, None::<&str>).map_err(|e| e.to_string())?;
    let abrir = MenuItem::with_id(app, "abrir", "Abrir Nativo", true, None::<&str>).map_err(|e| e.to_string())?;
    let sep = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let salir = MenuItem::with_id(app, "salir", "Salir", true, None::<&str>).map_err(|e| e.to_string())?;
    let menu = Menu::with_items(app, &[&cap, &abrir, &sep, &salir]).map_err(|e| e.to_string())?;
    let mut t = TrayIconBuilder::with_id(TRAY).tooltip("Nativo").menu(&menu).show_menu_on_left_click(false);
    if let Some(i) = app.default_window_icon() {
        t = t.icon(i.clone());
    }
    t.on_menu_event(|app, e| match e.id().as_ref() {
        "capturar" => capturar(app),
        "abrir" => abrir_principal(app),
        "salir" => app.exit(0),
        _ => {}
    })
    .on_tray_icon_event(|tray, e| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            abrir_principal(tray.app_handle());
        }
    })
    .build(app)
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Prende o apaga el modo burbuja y registra el atajo. Devuelve el atajo que quedó.
#[tauri::command]
pub fn burbuja_config(app: AppHandle, activa: bool, atajo: String, region: bool) -> Result<String, String> {
    let st = app.state::<Burbuja>();
    st.activa.store(activa, Ordering::SeqCst);
    st.region.store(region, Ordering::SeqCst);
    let gs = app.global_shortcut();
    if let Some(prev) = st.atajo.lock().unwrap().take() {
        let _ = gs.unregister(prev);
    }
    if !activa {
        let _ = app.remove_tray_by_id(TRAY);
        if let Some(w) = app.get_webview_window("burbuja") {
            let _ = w.hide();
        }
        return Ok(String::new());
    }
    bandeja(&app)?;
    let a = atajo.trim();
    if a.is_empty() {
        return Ok(String::new());
    }
    let sc: Shortcut = a.parse().map_err(|e| format!("el atajo «{a}» no es válido: {e}"))?;
    gs.register(sc).map_err(|e| format!("no se pudo registrar el atajo «{a}» (quizá lo usa otro programa): {e}"))?;
    *st.atajo.lock().unwrap() = Some(sc);
    Ok(a.to_string())
}

/// La ventana principal manda el texto de la respuesta (mientras llega y al final).
#[tauri::command]
pub fn burbuja_respuesta(app: AppHandle, texto: String, listo: bool, error: Option<String>) {
    let v = match error {
        Some(e) => json!({"fase": "error", "texto": e, "listo": true}),
        None => json!({"fase": if listo { "listo" } else { "pensando" }, "texto": texto, "listo": listo}),
    };
    poner_estado(&app, v);
}

#[tauri::command]
pub fn burbuja_estado(app: AppHandle) -> Value {
    app.state::<Burbuja>().estado.lock().unwrap().clone()
}

#[tauri::command]
pub fn burbuja_cerrar(app: AppHandle) {
    if let Some(w) = app.get_webview_window("burbuja") {
        let _ = w.hide();
    }
}

#[tauri::command]
pub fn burbuja_tamano(app: AppHandle, alto: f64) {
    if let Some(w) = app.get_webview_window("burbuja") {
        // la burbuja tiene tamaño fijo; esto queda por compatibilidad
        let _ = alto;
        let _ = w.set_size(LogicalSize::new(360.0, 240.0));
    }
}

/// «Abrir en Nativo»: la ventana principal con la conversación.
#[tauri::command]
pub fn burbuja_abrir(app: AppHandle) {
    burbuja_cerrar(app.clone());
    abrir_principal(&app);
    let _ = app.emit_to("main", "burbuja-abrir-chat", json!({}));
}

#[tauri::command]
pub fn burbuja_capturar(app: AppHandle) {
    capturar(&app);
}
