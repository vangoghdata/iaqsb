//! Modo burbuja: Nativo queda en la bandeja del sistema (junto al reloj). Con atajos de
//! teclado globales o con el menú del ícono se toma una captura (la pantalla completa o
//! una parte), el asistente la responde en la ventana principal (aunque esté oculta) y
//! la conversación sale en una burbuja pequeña, sin sonido y sin abrir la ventana.
//!
//! Atajos (se cambian en Ajustes): captura completa (Alt+Shift+Q), captura recortada
//! (Alt+Shift+W), abrir o cerrar el chat de la burbuja, listo para escribir
//! (Alt+Shift+Espacio) y conversación nueva (Alt+Shift+R). Las capturas y lo que se
//! escribe se suman a la misma conversación hasta que se pide una nueva.
//!
//! Modo ninja: en vez de abrir la burbuja, queda una marca diminuta en la esquina
//! inferior derecha (ventana `indicador`, que deja pasar los clics): una rayita
//! horizontal mientras el asistente piensa (o no hay respuesta) y vertical cuando
//! respondió, hasta que vuelva a pensar. La burbuja se abre solo con el atajo del chat.

use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

const TRAY: &str = "nativo-burbuja";
/// Tamaño fijo de la burbuja (la conversación se desplaza adentro).
const ANCHO: f64 = 360.0;
const ALTO: f64 = 290.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Accion {
    Completa,
    Recorte,
    Chat,
    Nueva,
}

#[derive(Default)]
pub struct Burbuja {
    pub activa: AtomicBool,
    capturando: AtomicBool,
    atajos: Mutex<Vec<(Shortcut, Accion)>>,
    /// Modo ninja: la marca de la esquina en vez de la burbuja.
    ninja: AtomicBool,
    /// Ventana que tenía el foco antes de abrir la burbuja con el atajo (se le devuelve al cerrarla).
    previa: Mutex<isize>,
    /// La conversación de la burbuja tal como la manda la ventana principal
    /// (mensajes, ocupado, error); la burbuja y la marca la piden al abrir.
    estado: Mutex<Value>,
}

/// Área útil del monitor principal (sin la barra de tareas), en unidades lógicas: (x, y, ancho, alto).
fn area(app: &AppHandle) -> Option<(f64, f64, f64, f64)> {
    let m = app.primary_monitor().ok()??;
    let esc = m.scale_factor();
    let a = m.work_area();
    Some((a.position.x as f64 / esc, a.position.y as f64 / esc, a.size.width as f64 / esc, a.size.height as f64 / esc))
}

fn esquina(app: &AppHandle, ancho: f64, alto: f64, margen: f64) -> (f64, f64) {
    match area(app) {
        Some((x, y, w, h)) => ((x + w - ancho - margen).max(0.0), (y + h - alto - margen).max(0.0)),
        None => (0.0, 0.0),
    }
}

/// La marca del modo ninja: una ventana diminuta en la esquina inferior derecha.
fn indicador(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(w) = app.get_webview_window("indicador") {
        return Ok(w);
    }
    let lado = 16.0;
    let (x, y) = esquina(app, lado, lado, 2.0);
    WebviewWindowBuilder::new(app, "indicador", WebviewUrl::App("index.html".into()))
        .title("Nativo")
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        // nunca toma el foco (al cerrar la burbuja, el foco vuelve a la ventana de antes)
        .focusable(false)
        .visible(false)
        .inner_size(lado, lado)
        .position(x, y)
        .build()
        .map_err(|e| e.to_string())
}

fn mostrar_indicador(app: &AppHandle) {
    // las ventanas se crean fuera del hilo de los comandos (en Windows, crearlas ahí no las muestra)
    let app = app.clone();
    std::thread::spawn(move || {
        if let Ok(w) = indicador(&app) {
            let lado = 16.0;
            let _ = w.set_size(LogicalSize::new(lado, lado));
            // Windows puede imponer un tamaño mínimo: la marca va en la esquina inferior
            // izquierda de la ventana y lo que sobra queda fuera de la pantalla, a la derecha
            let esc = w.scale_factor().unwrap_or(1.0);
            let alto = w.outer_size().map(|s| s.height as f64 / esc).unwrap_or(lado);
            if let Some((ax, ay, aw, ah)) = area(&app) {
                let x = ax + aw - lado - 2.0;
                let y = ay + ah - alto - 2.0;
                let _ = w.set_position(LogicalPosition::new(x, y));
            }
            // la marca no se toca: los clics pasan a lo que hay debajo
            let _ = w.set_ignore_cursor_events(true);
            let _ = w.set_focusable(false);
            sin_foco(&w);
            let _ = w.show();
            let _ = w.set_always_on_top(true);
        }
    });
}

fn es_ninja(app: &AppHandle) -> bool {
    app.try_state::<Burbuja>().map(|b| b.activa.load(Ordering::SeqCst) && b.ninja.load(Ordering::SeqCst)).unwrap_or(false)
}

/// La burbuja: ventana pequeña, sin bordes y encima de todo, junto al reloj.
fn ventana(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(w) = app.get_webview_window("burbuja") {
        return Ok(w);
    }
    let b = WebviewWindowBuilder::new(app, "burbuja", WebviewUrl::App("index.html".into()))
        .title("Nativo")
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .visible(false)
        .inner_size(ANCHO, ALTO);
    let (x, y) = esquina(app, ANCHO, ALTO, 12.0);
    b.position(x, y).build().map_err(|e| e.to_string())
}

/// Muestra la burbuja en la esquina del área útil; con `foco`, lista para escribir.
fn mostrar_burbuja(app: &AppHandle, foco: bool) {
    if let Ok(w) = ventana(app) {
        let _ = w.set_size(LogicalSize::new(ANCHO, ALTO));
        let _ = w.show();
        let _ = w.set_always_on_top(true);
        // en la esquina del área útil (encima de la marca en el modo ninja)
        let esc = w.scale_factor().unwrap_or(1.0);
        if let Ok(sz) = w.outer_size() {
            let (ww, hh) = (sz.width as f64 / esc, sz.height as f64 / esc);
            let (x, y) = esquina(app, ww, hh, if es_ninja(app) { 22.0 } else { 12.0 });
            let _ = w.set_position(LogicalPosition::new(x, y));
        }
        if foco {
            recordar_previa(app);
            let _ = w.set_focus();
            let _ = app.emit_to("burbuja", "burbuja-enfocar", json!({}));
        }
    }
}

fn burbuja_visible(app: &AppHandle) -> bool {
    app.get_webview_window("burbuja").and_then(|w| w.is_visible().ok()).unwrap_or(false)
}

fn cerrar_burbuja(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("burbuja") {
        let tenia_foco = w.is_focused().unwrap_or(false);
        let _ = w.hide();
        if tenia_foco {
            devolver_foco(app);
        }
    }
}

/// Windows: la ventana no se activa nunca (ni al hacer clic ni cuando otra se esconde).
#[cfg(windows)]
fn sin_foco(w: &tauri::WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW};
    if let Ok(h) = w.hwnd() {
        let h = h.0 as _;
        unsafe {
            let e = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, e | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as isize);
        }
    }
}
#[cfg(not(windows))]
fn sin_foco(_w: &tauri::WebviewWindow) {}

/// Windows: guarda la ventana que tiene el foco (si no es de Nativo) antes de enfocar la burbuja.
#[cfg(windows)]
fn recordar_previa(app: &AppHandle) {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let f = unsafe { GetForegroundWindow() } as isize;
    let propia = app.webview_windows().values().any(|w| w.hwnd().map(|h| h.0 as isize == f).unwrap_or(false));
    if f != 0 && !propia {
        if let Some(b) = app.try_state::<Burbuja>() {
            *b.previa.lock().unwrap() = f;
        }
    }
}
#[cfg(not(windows))]
fn recordar_previa(_app: &AppHandle) {}

/// Windows: al cerrar la burbuja, el foco vuelve a la ventana de antes.
#[cfg(windows)]
fn devolver_foco(app: &AppHandle) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindow, SetForegroundWindow};
    let h = app.try_state::<Burbuja>().map(|b| std::mem::take(&mut *b.previa.lock().unwrap())).unwrap_or(0);
    if h != 0 {
        unsafe {
            if IsWindow(h as _) != 0 {
                SetForegroundWindow(h as _);
            }
        }
    }
}
#[cfg(not(windows))]
fn devolver_foco(_app: &AppHandle) {}

/// Guarda el estado de la conversación y se lo pasa a la burbuja y a la marca.
fn poner_estado(app: &AppHandle, mut v: Value) {
    if !v.is_object() {
        v = json!({});
    }
    v["ninja"] = json!(es_ninja(app));
    if let Some(b) = app.try_state::<Burbuja>() {
        *b.estado.lock().unwrap() = v.clone();
    }
    let _ = app.emit_to("burbuja", "burbuja-texto", v.clone());
    let _ = app.emit_to("indicador", "burbuja-texto", v);
}

/// Cambia unos campos del estado (por ejemplo, «ocupado» mientras se toma la captura).
fn cambiar_estado(app: &AppHandle, cambios: Value) {
    let mut v = app.try_state::<Burbuja>().map(|b| b.estado.lock().unwrap().clone()).unwrap_or(Value::Null);
    if !v.is_object() {
        v = json!({"mensajes": []});
    }
    if let (Some(o), Some(c)) = (v.as_object_mut(), cambios.as_object()) {
        for (k, x) in c {
            o.insert(k.clone(), x.clone());
        }
    }
    poner_estado(app, v);
}

/// Lo que hace cada atajo (y el menú del ícono).
pub fn accion(app: &AppHandle, a: Accion) {
    match a {
        Accion::Completa => capturar(app, false),
        Accion::Recorte => capturar(app, true),
        Accion::Chat => alternar_chat(app),
        Accion::Nueva => {
            cambiar_estado(app, json!({"mensajes": [], "ocupado": false, "error": null}));
            let _ = app.emit_to("main", "burbuja-nueva", json!({}));
        }
    }
}

/// El atajo global que se pulsó: busca su acción.
pub fn atajo(app: &AppHandle, sc: &Shortcut) {
    let a = app.try_state::<Burbuja>().and_then(|b| b.atajos.lock().unwrap().iter().find(|(s, _)| s.id() == sc.id()).map(|(_, a)| *a));
    if let Some(a) = a {
        accion(app, a);
    }
}

/// Abre la burbuja lista para escribir, o la cierra si ya está abierta.
fn alternar_chat(app: &AppHandle) {
    if burbuja_visible(app) {
        cerrar_burbuja(app);
        return;
    }
    // fuera del hilo de los comandos: en Windows, una ventana creada ahí no se muestra
    let app = app.clone();
    std::thread::spawn(move || mostrar_burbuja(&app, true));
}

/// Toma la captura y se la pasa al asistente (en la ventana principal), en la conversación de la burbuja.
pub fn capturar(app: &AppHandle, region: bool) {
    let Some(st) = app.try_state::<Burbuja>() else { return };
    if st.capturando.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        // la burbuja y la marca no deben salir en la captura
        let abierta = burbuja_visible(&app);
        for l in ["burbuja", "indicador"] {
            if let Some(w) = app.get_webview_window(l) {
                let _ = w.hide();
            }
        }
        let r = captura(region);
        if let Some(st) = app.try_state::<Burbuja>() {
            st.capturando.store(false, Ordering::SeqCst);
        }
        let ninja = es_ninja(&app);
        match r {
            Ok(Some(png)) => {
                cambiar_estado(&app, json!({"ocupado": true, "error": null}));
                if ninja {
                    mostrar_indicador(&app);
                }
                if !ninja || abierta {
                    mostrar_burbuja(&app, false);
                }
                let _ = app.emit_to("main", "burbuja-captura", json!({"png": png}));
            }
            Ok(None) => {
                // la persona canceló el recorte
                if ninja {
                    mostrar_indicador(&app);
                }
                if abierta {
                    mostrar_burbuja(&app, false);
                }
            }
            Err(e) => {
                cambiar_estado(&app, json!({"ocupado": false, "error": e}));
                if ninja {
                    mostrar_indicador(&app);
                }
                if !ninja || abierta {
                    mostrar_burbuja(&app, false);
                }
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
    let item = |id: &str, txt: &str| MenuItem::with_id(app, id, txt, true, None::<&str>).map_err(|e| e.to_string());
    let completa = item("completa", "Capturar la pantalla y preguntar")?;
    let recorte = item("recorte", "Recortar y preguntar")?;
    let chat = item("chat", "Abrir el chat")?;
    let nueva = item("nueva", "Conversación nueva")?;
    let abrir = item("abrir", "Abrir Nativo")?;
    let sep = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let salir = item("salir", "Salir")?;
    let menu = Menu::with_items(app, &[&completa, &recorte, &chat, &nueva, &abrir, &sep, &salir]).map_err(|e| e.to_string())?;
    let mut t = TrayIconBuilder::with_id(TRAY).tooltip("Nativo").menu(&menu).show_menu_on_left_click(false);
    if let Some(i) = app.default_window_icon() {
        t = t.icon(i.clone());
    }
    t.on_menu_event(|app, e| match e.id().as_ref() {
        "completa" => accion(app, Accion::Completa),
        "recorte" => accion(app, Accion::Recorte),
        "chat" => accion(app, Accion::Chat),
        "nueva" => accion(app, Accion::Nueva),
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

/// Los atajos del modo burbuja ('' = sin atajo).
#[derive(Deserialize, Default)]
pub struct Atajos {
    #[serde(default)]
    completa: String,
    #[serde(default)]
    recorte: String,
    #[serde(default)]
    chat: String,
    #[serde(default)]
    nueva: String,
}

/// Prende o apaga el modo burbuja y registra los atajos. Devuelve los errores de los
/// atajos que no se pudieron registrar (vacío si todo quedó bien).
#[tauri::command]
pub fn burbuja_config(app: AppHandle, activa: bool, atajos: Atajos, ninja: Option<bool>) -> Result<String, String> {
    let st = app.state::<Burbuja>();
    st.activa.store(activa, Ordering::SeqCst);
    st.ninja.store(ninja.unwrap_or(false), Ordering::SeqCst);
    if activa && ninja.unwrap_or(false) {
        mostrar_indicador(&app);
    } else if let Some(w) = app.get_webview_window("indicador") {
        let _ = w.hide();
    }
    let gs = app.global_shortcut();
    for (sc, _) in st.atajos.lock().unwrap().drain(..) {
        let _ = gs.unregister(sc);
    }
    if !activa {
        let _ = app.remove_tray_by_id(TRAY);
        cerrar_burbuja(&app);
        return Ok(String::new());
    }
    bandeja(&app)?;
    let mut errores = Vec::new();
    let mut nuevos = Vec::new();
    for (txt, a) in [(&atajos.completa, Accion::Completa), (&atajos.recorte, Accion::Recorte), (&atajos.chat, Accion::Chat), (&atajos.nueva, Accion::Nueva)] {
        let txt = txt.trim();
        if txt.is_empty() {
            continue;
        }
        let sc: Shortcut = match txt.parse() {
            Ok(s) => s,
            Err(e) => {
                errores.push(format!("el atajo «{txt}» no es válido: {e}"));
                continue;
            }
        };
        if nuevos.iter().any(|(s, _): &(Shortcut, Accion)| s.id() == sc.id()) {
            errores.push(format!("el atajo «{txt}» está repetido"));
            continue;
        }
        match gs.register(sc) {
            Ok(()) => nuevos.push((sc, a)),
            Err(e) => errores.push(format!("no se pudo registrar el atajo «{txt}» (quizá lo usa otro programa): {e}")),
        }
    }
    *st.atajos.lock().unwrap() = nuevos;
    if errores.is_empty() {
        Ok(String::new())
    } else {
        Err(errores.join("; "))
    }
}

/// La ventana principal manda la conversación de la burbuja (mientras llega la respuesta y al final).
#[tauri::command]
pub fn burbuja_chat(app: AppHandle, estado: Value) {
    poner_estado(&app, estado);
}

#[tauri::command]
pub fn burbuja_estado(app: AppHandle) -> Value {
    app.state::<Burbuja>().estado.lock().unwrap().clone()
}

#[tauri::command]
pub fn burbuja_cerrar(app: AppHandle) {
    cerrar_burbuja(&app);
}

/// Pregunta escrita en la burbuja: la responde la ventana principal en la misma conversación.
#[tauri::command]
pub fn burbuja_preguntar(app: AppHandle, texto: String) {
    cambiar_estado(&app, json!({"ocupado": true, "error": null}));
    let _ = app.emit_to("main", "burbuja-pregunta", json!({"texto": texto}));
}

/// «Abrir en Nativo»: la ventana principal con la conversación.
#[tauri::command]
pub fn burbuja_abrir(app: AppHandle) {
    cerrar_burbuja(&app);
    abrir_principal(&app);
    let _ = app.emit_to("main", "burbuja-abrir-chat", json!({}));
}

/// Botones de la burbuja: «completa», «recorte», «nueva» o «chat».
#[tauri::command]
pub fn burbuja_accion(app: AppHandle, que: String) {
    let a = match que.as_str() {
        "completa" => Accion::Completa,
        "recorte" => Accion::Recorte,
        "nueva" => Accion::Nueva,
        _ => Accion::Chat,
    };
    accion(&app, a);
}
