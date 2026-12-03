//! El asistente con la suscripción de la persona: en vez de llamar a una API con clave,
//! la app abre el programa oficial que la persona ya tiene instalado y con su sesión
//! iniciada —Claude Code (`claude`, plan de Claude) o Codex (`codex`, plan de ChatGPT)—,
//! le conecta el servidor MCP de Nativo (resolver, guías, carpeta del curso…) y pasa a la
//! ventana cada línea JSON que escribe mientras responde. Nativo nunca toca la cuenta ni
//! la sesión: las maneja el programa de cada empresa.
//!
//! - `agente_estado {motor, ruta?}`: si está instalado, dónde, su versión y si hay sesión.
//! - `agente_enviar {id, motor, …}`: un turno de la conversación (nueva o continuada).
//!   Emite `agente-evento {id, linea}` por cada línea y `agente-evento {id, fin, codigo, error}`.
//! - `agente_detener {id}`: detiene el turno en curso.
//! - `agente_iniciar_sesion {motor}`: abre una terminal con `claude auth login` o `codex login`.

use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Default)]
pub struct Agentes {
    vivos: Arc<Mutex<HashMap<String, Arc<Mutex<Child>>>>>,
}

const SIN_VENTANA: u32 = 0x0800_0000;

fn sin_ventana(c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(SIN_VENTANA);
    }
    #[cfg(not(windows))]
    let _ = c;
}

fn casa() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default()
}

/// PATH con los lugares donde suelen quedar estos programas (una app de escritorio en
/// macOS o Linux no hereda el PATH de la terminal).
fn path_ampliado() -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    let h = casa();
    let mut extra = vec![h.join(".local/bin"), h.join(".npm-global/bin"), h.join(".bun/bin"), h.join(".claude/local"), h.join(".volta/bin")];
    if cfg!(windows) {
        if let Some(a) = std::env::var_os("APPDATA") {
            extra.push(PathBuf::from(a).join("npm"));
        }
        extra.push(PathBuf::from(r"C:\Program Files\nodejs"));
    } else {
        extra.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
        // lo que agregue la terminal de la persona (nvm, asdf…)
        if let Some(sh) = std::env::var_os("SHELL") {
            if let Ok(o) = Command::new(sh).args(["-lc", "printf %s \"$PATH\""]).output() {
                extra.extend(std::env::split_paths(&String::from_utf8_lossy(&o.stdout).to_string()).collect::<Vec<_>>());
            }
        }
    }
    for d in extra {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

fn en_path(nombres: &[&str], path: &std::ffi::OsStr) -> Option<PathBuf> {
    for d in std::env::split_paths(path) {
        for n in nombres {
            let p = d.join(n);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Cómo se ejecuta cada programa: (ejecutable, argumentos previos).
fn programa(motor: &str, ruta: Option<&str>) -> Option<(PathBuf, Vec<String>)> {
    let path = path_ampliado();
    if let Some(r) = ruta.map(str::trim).filter(|r| !r.is_empty()) {
        let p = PathBuf::from(r);
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("js")) {
            let node = en_path(&["node.exe", "node"], &path)?;
            return Some((node, vec![r.to_string()]));
        }
        return p.is_file().then(|| (p, vec![]));
    }
    match motor {
        "claude-code" => {
            let mut c = vec![casa().join(".local/bin").join(if cfg!(windows) { "claude.exe" } else { "claude" })];
            if let Some(a) = std::env::var_os("APPDATA") {
                c.push(PathBuf::from(a).join(r"npm\node_modules\@anthropic-ai\claude-code\bin\claude.exe"));
            }
            if let Some(p) = c.into_iter().find(|p| p.is_file()) {
                return Some((p, vec![]));
            }
            en_path(&["claude.exe", "claude"], &path).map(|p| (p, vec![]))
        }
        "codex" => {
            // en Windows, el paquete de npm se corre con node (codex.js prepara lo que necesita)
            if cfg!(windows) {
                if let Some(a) = std::env::var_os("APPDATA") {
                    let js = PathBuf::from(a).join(r"npm\node_modules\@openai\codex\bin\codex.js");
                    if js.is_file() {
                        if let Some(node) = en_path(&["node.exe"], &path) {
                            return Some((node, vec![js.to_string_lossy().to_string()]));
                        }
                    }
                }
                return en_path(&["codex.exe"], &path).map(|p| (p, vec![]));
            }
            en_path(&["codex"], &path).map(|p| (p, vec![]))
        }
        _ => None,
    }
}

fn comando(motor: &str, ruta: Option<&str>) -> Result<Command, String> {
    let (exe, previos) = programa(motor, ruta).ok_or_else(|| {
        if motor == "codex" {
            "No se encontró Codex. Instálalo con «npm install -g @openai/codex» (necesita Node.js) y vuelve a intentarlo.".to_string()
        } else {
            "No se encontró Claude Code. Instálalo desde https://claude.com/code (o con «npm install -g @anthropic-ai/claude-code») y vuelve a intentarlo.".to_string()
        }
    })?;
    let mut c = Command::new(exe);
    c.args(previos).env("PATH", path_ampliado());
    sin_ventana(&mut c);
    Ok(c)
}

/// Carpeta de trabajo de los agentes (así no leen las instrucciones de ningún proyecto).
fn carpeta(app: &AppHandle) -> PathBuf {
    let d = app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir()).join("agente");
    let _ = std::fs::create_dir_all(&d);
    d
}

#[tauri::command]
pub async fn agente_estado(motor: String, ruta: Option<String>) -> Value {
    tauri::async_runtime::spawn_blocking(move || {
        let Some((exe, previos)) = programa(&motor, ruta.as_deref()) else {
            return json!({"instalado": false});
        };
        let correr = |args: &[&str]| {
            let mut c = Command::new(&exe);
            c.args(&previos).args(args).env("PATH", path_ampliado()).stdin(Stdio::null());
            sin_ventana(&mut c);
            c.output().ok()
        };
        let version = correr(&["--version"]).map(|o| String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").trim().chars().take(60).collect::<String>()).unwrap_or_default();
        let (sesion, detalle) = if motor == "codex" {
            match correr(&["login", "status"]) {
                Some(o) => {
                    let t = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
                    (o.status.success() && !t.to_lowercase().contains("not logged"), t.trim().to_string())
                }
                None => (false, String::new()),
            }
        } else {
            match correr(&["auth", "status"]) {
                Some(o) => {
                    let v: Value = serde_json::from_slice(&o.stdout).unwrap_or(Value::Null);
                    (v["loggedIn"].as_bool().unwrap_or(false), v["authMethod"].as_str().unwrap_or("").to_string())
                }
                None => (false, String::new()),
            }
        };
        json!({"instalado": true, "ruta": exe.to_string_lossy(), "version": version, "sesion": sesion, "detalle": detalle})
    })
    .await
    .unwrap_or(json!({"instalado": false}))
}

/// Abre una terminal visible con el inicio de sesión del programa (lo hace la persona).
#[tauri::command]
pub fn agente_iniciar_sesion(motor: String, ruta: Option<String>) -> Result<(), String> {
    let (exe, previos) = programa(&motor, ruta.as_deref()).ok_or("el programa no está instalado")?;
    let mut partes: Vec<String> = vec![exe.to_string_lossy().to_string()];
    partes.extend(previos);
    partes.extend(if motor == "codex" { vec!["login".to_string()] } else { vec!["auth".into(), "login".into()] });
    #[cfg(windows)]
    {
        // una consola nueva con «cmd /k "<programa>" auth login»; la línea va tal cual (raw_arg):
        // con el escape normal de Rust, cmd recibe \" y no reconoce el programa
        use std::os::windows::process::CommandExt;
        let linea = partes.iter().map(|p| format!("\"{p}\"")).collect::<Vec<_>>().join(" ");
        Command::new("cmd")
            .raw_arg(format!("/k \"{linea}\""))
            .creation_flags(0x0000_0010) // CREATE_NEW_CONSOLE
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        let linea = partes.iter().map(|p| format!("'{}'", p.replace('\'', "'\\''"))).collect::<Vec<_>>().join(" ");
        Command::new("osascript").args(["-e", &format!("tell application \"Terminal\" to do script \"{}\"", linea.replace('"', "\\\"")), "-e", "tell application \"Terminal\" to activate"]).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let linea = partes.iter().map(|p| format!("'{}'", p.replace('\'', "'\\''"))).collect::<Vec<_>>().join(" ");
        let mut ok = false;
        for (t, a) in [("x-terminal-emulator", "-e"), ("gnome-terminal", "--"), ("konsole", "-e"), ("xterm", "-e")] {
            if Command::new(t).arg(a).args(["sh", "-c", &format!("{linea}; exec sh")]).spawn().is_ok() {
                ok = true;
                break;
            }
        }
        if !ok {
            return Err(format!("Abre una terminal y escribe: {linea}"));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct Turno {
    id: String,
    motor: String,
    ruta: Option<String>,
    /// Texto de la pregunta (con lo que la app agrega: estado, adjuntos de texto…).
    texto: String,
    /// Imágenes de la pregunta: [{media_type, data (base64)}].
    #[serde(default)]
    imagenes: Vec<Value>,
    /// Instrucciones (solo al empezar la conversación).
    #[serde(default)]
    sistema: String,
    /// Sesión del programa para continuar la conversación.
    sesion: Option<String>,
    modelo: Option<String>,
    esfuerzo: Option<String>,
    /// Servidor MCP de Nativo.
    mcp: String,
}

fn b64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut buf, mut n) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        } as u32;
        buf = buf << 6 | v;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((buf >> n) as u8);
        }
    }
    out
}

#[tauri::command]
pub fn agente_enviar(app: AppHandle, turno: Turno) -> Result<(), String> {
    let dir = carpeta(&app);
    let id = turno.id.clone();
    let mut c = comando(&turno.motor, turno.ruta.as_deref())?;
    c.current_dir(&dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let modelo = turno.modelo.clone().filter(|m| !m.trim().is_empty());
    let esfuerzo = turno.esfuerzo.clone().filter(|e| !e.is_empty() && e != "auto");
    // lo que va por la entrada estándar
    let entrada: Vec<u8>;
    if turno.motor == "codex" {
        // codex exec --json: la pregunta por la entrada estándar; las instrucciones van al
        // comienzo de la primera pregunta; las imágenes, como archivos
        let mut args: Vec<String> = vec!["exec".into()];
        if let Some(s) = turno.sesion.as_deref().filter(|s| !s.is_empty()) {
            args.extend(["resume".into(), s.to_string()]);
        }
        args.extend(["--json", "--skip-git-repo-check"].map(String::from));
        let mcp = turno.mcp.replace('\\', "\\\\").replace('"', "\\\"");
        for kv in [
            "approval_policy=\"never\"".to_string(),
            "sandbox_mode=\"read-only\"".to_string(),
            format!("mcp_servers.nativo.command=\"{mcp}\""),
            "mcp_servers.nativo.startup_timeout_sec=30".to_string(),
            "mcp_servers.nativo.tool_timeout_sec=600".to_string(),
        ] {
            args.extend(["-c".into(), kv]);
        }
        if let Some(e) = &esfuerzo {
            let e = match e.as_str() {
                "max" | "xhigh" => "xhigh",
                x => x,
            };
            args.extend(["-c".into(), format!("model_reasoning_effort=\"{e}\"")]);
        }
        if let Some(m) = &modelo {
            args.extend(["-m".into(), m.clone()]);
        }
        for (k, im) in turno.imagenes.iter().enumerate() {
            let mt = im["media_type"].as_str().unwrap_or("image/png");
            let ext = mt.rsplit('/').next().unwrap_or("png");
            let p = dir.join(format!("imagen-{id}-{k}.{ext}"));
            if std::fs::write(&p, b64_decode(im["data"].as_str().unwrap_or(""))).is_ok() {
                args.extend(["-i".into(), p.to_string_lossy().to_string()]);
            }
        }
        args.push("-".into());
        c.args(&args);
        let mut texto = String::new();
        if !turno.sistema.trim().is_empty() {
            texto.push_str(&format!("<instructions>\n{}\n</instructions>\n\n", turno.sistema));
        }
        texto.push_str(&turno.texto);
        entrada = texto.into_bytes();
    } else {
        // claude -p con entrada y salida en JSON por líneas; sin las herramientas de programación
        // (solo las de Nativo por MCP), y sin preguntar permisos (lo que no está permitido se niega)
        let mcp_cfg = dir.join(format!("mcp-{id}.json"));
        std::fs::write(&mcp_cfg, serde_json::to_vec(&json!({"mcpServers": {"nativo": {"command": turno.mcp}}})).unwrap()).map_err(|e| e.to_string())?;
        let mut args: Vec<String> = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--strict-mcp-config", "--allowedTools", "mcp__nativo", "--permission-prompts", "none"]
            .map(String::from)
            .to_vec();
        args.extend(["--mcp-config".into(), mcp_cfg.to_string_lossy().to_string(), "--tools".into(), String::new()]);
        if !turno.sistema.trim().is_empty() {
            let f = dir.join(format!("sistema-{id}.md"));
            std::fs::write(&f, &turno.sistema).map_err(|e| e.to_string())?;
            args.extend(["--system-prompt-file".into(), f.to_string_lossy().to_string()]);
        }
        if let Some(s) = turno.sesion.as_deref().filter(|s| !s.is_empty()) {
            args.extend(["--resume".into(), s.to_string()]);
        }
        if let Some(m) = &modelo {
            args.extend(["--model".into(), m.clone()]);
        }
        if let Some(e) = &esfuerzo {
            args.extend(["--effort".into(), e.clone()]);
        }
        c.args(&args);
        let mut contenido: Vec<Value> = turno.imagenes.iter().map(|im| json!({"type": "image", "source": {"type": "base64", "media_type": im["media_type"], "data": im["data"]}})).collect();
        contenido.push(json!({"type": "text", "text": turno.texto}));
        let mut l = serde_json::to_vec(&json!({"type": "user", "message": {"role": "user", "content": contenido}})).unwrap();
        l.push(b'\n');
        entrada = l;
    }
    let mut hijo = c.spawn().map_err(|e| format!("no se pudo abrir el programa: {e}"))?;
    let mut stdin = hijo.stdin.take();
    let stdout = hijo.stdout.take();
    let stderr = hijo.stderr.take();
    let hijo = Arc::new(Mutex::new(hijo));
    let estado = app.state::<Agentes>();
    estado.vivos.lock().unwrap().insert(id.clone(), hijo.clone());
    let vivos = estado.vivos.clone();
    // la entrada se escribe aparte (puede ser grande) y se cierra: así el programa sabe que terminó
    std::thread::spawn(move || {
        if let Some(mut s) = stdin.take() {
            let _ = s.write_all(&entrada);
        }
    });
    let errores = Arc::new(Mutex::new(String::new()));
    if let Some(mut e) = stderr {
        let errores = errores.clone();
        std::thread::spawn(move || {
            let mut t = String::new();
            let _ = e.read_to_string(&mut t);
            *errores.lock().unwrap() = t;
        });
    }
    let app2 = app.clone();
    std::thread::spawn(move || {
        if let Some(o) = stdout {
            for linea in BufReader::new(o).lines().map_while(Result::ok) {
                if !linea.trim().is_empty() {
                    let _ = app2.emit_to("main", "agente-evento", json!({"id": id, "linea": linea}));
                }
            }
        }
        // sin quedarse con el candado mientras espera (así «Detener» lo puede cerrar)
        let codigo = loop {
            if let Ok(Some(s)) = hijo.lock().unwrap().try_wait() {
                break s.code();
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        // un momento para que termine de leerse la salida de errores
        std::thread::sleep(std::time::Duration::from_millis(150));
        let err = errores.lock().unwrap().clone();
        let err: String = err.lines().filter(|l| !l.trim().is_empty()).rev().take(12).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
        vivos.lock().unwrap().remove(&id);
        for f in [format!("mcp-{id}.json"), format!("sistema-{id}.md")] {
            let _ = std::fs::remove_file(carpeta(&app2).join(f));
        }
        if let Ok(rd) = std::fs::read_dir(carpeta(&app2)) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with(&format!("imagen-{id}-")) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        let _ = app2.emit_to("main", "agente-evento", json!({"id": id, "fin": true, "codigo": codigo, "error": err}));
    });
    Ok(())
}

#[tauri::command]
pub fn agente_detener(app: AppHandle, id: String) {
    let h = app.state::<Agentes>().vivos.lock().unwrap().get(&id).cloned();
    if let Some(h) = h {
        let mut h = h.lock().unwrap();
        #[cfg(windows)]
        {
            // el programa abre otros (el servidor MCP, node): se cierra todo el árbol
            let pid = h.id().to_string();
            let mut k = Command::new("taskkill");
            k.args(["/PID", &pid, "/T", "/F"]);
            sin_ventana(&mut k);
            if k.status().map(|s| s.success()).unwrap_or(false) {
                return;
            }
        }
        let _ = h.kill();
    }
}
