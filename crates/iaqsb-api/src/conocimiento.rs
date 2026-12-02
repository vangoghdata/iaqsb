//! Carpeta de conocimiento: el material de un curso (diapositivas, PDF, Word, Excel,
//! notas, guiones de R o Python…) que la persona pone en una carpeta para que el
//! asistente lo conozca y responda con base en él.
//!
//! - `knowledge_scan {folder, include_text?}`: lee la carpeta (con subcarpetas) y saca el
//!   texto de cada archivo, dividido en partes (diapositivas, páginas, hojas o trozos).
//! - `knowledge_search {folder, query, max_results?}`: busca en las partes (BM25 sin tildes).
//! - `knowledge_read {folder, path, from?, to?}`: el texto de un archivo (o de unas partes).
//!
//! El texto de cada archivo queda en memoria mientras no cambie (tamaño y fecha), así
//! que volver a leer la carpeta es rápido.

use crate::{ApiError, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// Archivos que se leen como máximo (los demás se listan sin texto).
const MAX_ARCHIVOS: usize = 400;
/// Archivos más grandes que esto no se leen.
const MAX_BYTES: u64 = 80 * 1024 * 1024;
/// Texto máximo por archivo.
const MAX_TEXTO: usize = 400_000;
/// Largo de los trozos de los archivos de texto.
const TROZO: usize = 2_500;

#[derive(Clone)]
struct Leido {
    tipo: &'static str,
    /// (ubicación, texto): «Diapositiva 3», «Página 2», «Hoja Datos», «Parte 1»…
    partes: Vec<(String, String)>,
    nota: Option<String>,
}

type Cache = HashMap<PathBuf, (u64, Option<SystemTime>, Leido)>;
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn malo<T>(m: impl Into<String>) -> Result<T> {
    Err(ApiError::BadInput(m.into()))
}

fn extension(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Archivos de la carpeta (con subcarpetas, sin ocultos), ordenados.
fn archivos(raiz: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut pila = vec![(raiz.to_path_buf(), 0)];
    while let Some((d, nivel)) = pila.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let nombre = e.file_name().to_string_lossy().to_string();
            if nombre.starts_with('.') || nombre.starts_with("~$") {
                continue;
            }
            if p.is_dir() {
                if nivel < 6 {
                    pila.push((p, nivel + 1));
                }
            } else {
                out.push(p);
            }
            if out.len() > MAX_ARCHIVOS * 2 {
                break;
            }
        }
    }
    out.sort();
    out
}

fn trozos(texto: &str, nombre: &str) -> Vec<(String, String)> {
    let mut partes = vec![];
    let mut actual = String::new();
    for linea in texto.lines() {
        if actual.len() + linea.len() > TROZO && !actual.trim().is_empty() {
            partes.push((format!("{nombre} {}", partes.len() + 1), std::mem::take(&mut actual)));
        }
        actual.push_str(linea);
        actual.push('\n');
    }
    if !actual.trim().is_empty() {
        partes.push((format!("{nombre} {}", partes.len() + 1), actual));
    }
    partes
}

fn sin_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut dentro = false;
    let bajo = s.to_lowercase();
    // sin scripts ni estilos
    let mut i = 0;
    let b = s.as_bytes();
    while i < b.len() {
        if !dentro && (bajo[i..].starts_with("<script") || bajo[i..].starts_with("<style")) {
            let fin = if bajo[i..].starts_with("<script") { "</script>" } else { "</style>" };
            match bajo[i..].find(fin) {
                Some(k) => {
                    i += k + fin.len();
                    continue;
                }
                None => break,
            }
        }
        let c = s[i..].chars().next().unwrap();
        if c == '<' {
            dentro = true;
        } else if c == '>' {
            dentro = false;
            out.push(' ');
        } else if !dentro {
            out.push(c);
        }
        i += c.len_utf8();
    }
    out.split('\n').map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

fn pdf_paginas(bytes: &[u8]) -> std::result::Result<Vec<String>, String> {
    // pdf-extract puede entrar en pánico con PDF raros: se atrapa
    let b = bytes.to_vec();
    match std::panic::catch_unwind(move || pdf_extract::extract_text_from_mem_by_pages(&b)) {
        Ok(Ok(p)) => Ok(p),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("no se pudo leer el PDF".into()),
    }
}

fn leer_archivo(p: &Path, bytes_len: u64) -> Leido {
    let ext = extension(p);
    let nada = |tipo: &'static str, nota: &str| Leido { tipo, partes: vec![], nota: Some(nota.to_string()) };
    if bytes_len > MAX_BYTES {
        return nada("grande", "muy grande para leerlo");
    }
    let leer = || std::fs::read(p).map_err(|e| e.to_string());
    match ext.as_str() {
        "pptx" | "docx" | "pptm" | "docm" => match leer() {
            Ok(b) => match crate::cursos::borradores::texto_office(&b, MAX_TEXTO) {
                Ok(v) => {
                    let txt = v["text"].as_str().unwrap_or("").to_string();
                    if v["tipo"] == "pptx" {
                        let mut partes = vec![];
                        for bloque in txt.split("## Diapositiva ").skip(1) {
                            let (num, resto) = bloque.split_once('\n').unwrap_or((bloque, ""));
                            partes.push((format!("Diapositiva {}", num.trim()), resto.trim().to_string()));
                        }
                        let vacias = partes.iter().filter(|(_, t)| t.trim().is_empty()).count();
                        let nota = (vacias > 0).then(|| format!("{vacias} diapositivas sin texto (imágenes o tablas pegadas como imagen)"));
                        Leido { tipo: "presentación", partes, nota }
                    } else {
                        Leido { tipo: "documento", partes: trozos(&txt, "Parte"), nota: None }
                    }
                }
                Err(e) => nada("documento", &e.to_string()),
            },
            Err(e) => nada("documento", &e),
        },
        "xlsx" | "xlsm" => match leer() {
            Ok(b) => match iaqsb_core::xlsx::read(&b) {
                Ok(hojas) => {
                    let mut partes = vec![];
                    for h in &hojas {
                        let mut t = String::new();
                        for fila in h.trimmed() {
                            let f = fila.iter().map(|c| c.text()).collect::<Vec<_>>().join("\t");
                            if !f.trim().is_empty() {
                                t.push_str(&f);
                                t.push('\n');
                            }
                            if t.len() > 60_000 {
                                t.push_str("[…]\n");
                                break;
                            }
                        }
                        partes.push((format!("Hoja {}", h.name), t));
                    }
                    Leido { tipo: "libro de Excel", partes, nota: None }
                }
                Err(e) => nada("libro de Excel", &e),
            },
            Err(e) => nada("libro de Excel", &e),
        },
        "pdf" => match leer() {
            Ok(b) => match pdf_paginas(&b) {
                Ok(pags) => {
                    let partes: Vec<_> = pags.into_iter().enumerate().map(|(i, t)| (format!("Página {}", i + 1), t.trim().to_string())).collect();
                    let con = partes.iter().filter(|(_, t)| !t.is_empty()).count();
                    let nota = (con == 0).then(|| "PDF sin texto (escaneado): adjúntalo al chat para que el modelo lo vea".to_string());
                    Leido { tipo: "PDF", partes, nota }
                }
                Err(e) => nada("PDF", &e),
            },
            Err(e) => nada("PDF", &e),
        },
        "md" | "txt" | "csv" | "tsv" | "r" | "py" | "json" | "tex" | "bib" | "rmd" | "qmd" | "m" | "jl" | "sql" | "iaqsb" | "lpp" | "lp" | "mps" => match leer() {
            Ok(b) => {
                let t = String::from_utf8_lossy(&b).chars().take(MAX_TEXTO).collect::<String>();
                let tipo = match ext.as_str() {
                    "md" | "txt" => "notas",
                    "csv" | "tsv" | "json" => "datos",
                    _ => "código",
                };
                Leido { tipo, partes: trozos(&t, "Parte"), nota: None }
            }
            Err(e) => nada("texto", &e),
        },
        "html" | "htm" => match leer() {
            Ok(b) => Leido { tipo: "página web", partes: trozos(&sin_html(&String::from_utf8_lossy(&b)), "Parte"), nota: None },
            Err(e) => nada("página web", &e),
        },
        "exe" | "msi" | "app" | "dmg" => nada("programa", "programa (no se lee; el asistente sabe que está)"),
        "zip" | "ncourse" | "rar" | "7z" => nada("comprimido", "comprimido (no se lee: descomprímelo en la carpeta)"),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => nada("imagen", "imagen (no se lee: adjúntala al chat para que el modelo la vea)"),
        "xls" | "ppt" | "doc" => nada("formato antiguo", "formato antiguo de Office: guárdalo como .xlsx, .pptx o .docx"),
        _ => nada("otro", "no se lee"),
    }
}

/// Lee la carpeta: (ruta relativa, bytes, leído).
fn escanear(carpeta: &str) -> Result<(PathBuf, Vec<(String, u64, Leido)>, bool)> {
    let raiz = PathBuf::from(carpeta.trim());
    if carpeta.trim().is_empty() {
        return malo("falta la carpeta");
    }
    if !raiz.is_dir() {
        return malo(format!("no existe la carpeta {carpeta}"));
    }
    let lista = archivos(&raiz);
    let recortada = lista.len() > MAX_ARCHIVOS;
    let mut out = vec![];
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let c = cache.get_or_insert_with(HashMap::new);
    for p in lista.into_iter().take(MAX_ARCHIVOS) {
        let md = std::fs::metadata(&p).ok();
        let len = md.as_ref().map(|m| m.len()).unwrap_or(0);
        let fecha = md.and_then(|m| m.modified().ok());
        let leido = match c.get(&p) {
            Some((l, f, x)) if *l == len && *f == fecha => x.clone(),
            _ => {
                let x = leer_archivo(&p, len);
                c.insert(p.clone(), (len, fecha, x.clone()));
                x
            }
        };
        let rel = p.strip_prefix(&raiz).unwrap_or(&p).to_string_lossy().replace('\\', "/");
        out.push((rel, len, leido));
    }
    Ok((raiz, out, recortada))
}

fn texto_de(l: &Leido) -> String {
    l.partes
        .iter()
        .filter(|(_, t)| !t.trim().is_empty())
        .map(|(u, t)| format!("[{u}]\n{}", t.trim()))
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub fn scan(args: &Value) -> Result<Value> {
    let carpeta = args.get("folder").and_then(|v| v.as_str()).unwrap_or("");
    let con_texto = args.get("include_text").and_then(|v| v.as_bool()).unwrap_or(false);
    let (raiz, lista, recortada) = escanear(carpeta)?;
    let mut total = 0usize;
    let archivos: Vec<Value> = lista
        .iter()
        .map(|(rel, len, l)| {
            let texto = texto_de(l);
            let chars = texto.chars().count();
            total += chars;
            let mut o = json!({
                "path": rel,
                "kind": l.tipo,
                "bytes": len,
                "chars": chars,
                "parts": l.partes.len(),
                "titles": l.partes.iter().filter(|(_, t)| !t.trim().is_empty()).take(80).map(|(u, t)| format!("{u}: {}", t.lines().find(|x| !x.trim().is_empty()).unwrap_or("").chars().take(90).collect::<String>())).collect::<Vec<_>>(),
            });
            if let Some(n) = &l.nota {
                o["note"] = json!(n);
            }
            if con_texto {
                o["text"] = json!(texto);
            }
            o
        })
        .collect();
    Ok(json!({"folder": raiz.to_string_lossy(), "files": archivos, "total_chars": total, "truncated": recortada}))
}

/// Minúsculas, sin tildes y en palabras.
fn palabras(s: &str) -> Vec<String> {
    let norm: String = s
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'Á' | 'À' | 'Ä' | 'Â' | 'ã' | 'Ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'Ó' | 'Ò' | 'Ö' | 'Ô' | 'õ' | 'Õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'u',
            'ñ' | 'Ñ' => 'n',
            'ç' | 'Ç' => 'c',
            c if c.is_alphanumeric() => c.to_ascii_lowercase(),
            _ => ' ',
        })
        .collect();
    const VACIAS: &[&str] = &[
        "de", "la", "el", "en", "y", "a", "los", "las", "del", "se", "que", "por", "un", "una", "con", "para", "es", "al", "lo", "como", "mas", "o", "su", "sus", "the", "of", "and", "to", "in", "is", "for", "on", "with", "as", "by", "an", "be", "this", "that", "da", "do", "em", "os", "as", "no", "na", "e",
    ];
    norm.split_whitespace().filter(|w| w.len() > 1 && !VACIAS.contains(w)).map(|w| w.to_string()).collect()
}

pub fn search(args: &Value) -> Result<Value> {
    let carpeta = args.get("folder").and_then(|v| v.as_str()).unwrap_or("");
    let consulta = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
    let max = args.get("max_results").and_then(|v| v.as_u64()).unwrap_or(8).clamp(1, 30) as usize;
    let q = palabras(consulta);
    if q.is_empty() {
        return malo("falta query (las palabras que se buscan)");
    }
    let (_, lista, _) = escanear(carpeta)?;
    // las partes de todos los archivos (el nombre del archivo cuenta como parte del texto)
    let mut docs: Vec<(&str, &str, &str, Vec<String>)> = vec![];
    for (rel, _, l) in &lista {
        for (u, t) in &l.partes {
            if t.trim().is_empty() {
                continue;
            }
            let mut w = palabras(t);
            w.extend(palabras(rel));
            docs.push((rel.as_str(), u.as_str(), t.as_str(), w));
        }
    }
    let n = docs.len().max(1) as f64;
    let prom = docs.iter().map(|d| d.3.len()).sum::<usize>() as f64 / n;
    let mut df: HashMap<&str, usize> = HashMap::new();
    for term in &q {
        df.insert(term.as_str(), docs.iter().filter(|d| d.3.iter().any(|w| w == term || (term.len() > 4 && w.starts_with(term.as_str())))).count());
    }
    let (k1, b) = (1.4, 0.75);
    let mut puntos: Vec<(f64, usize)> = docs
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let largo = d.3.len() as f64;
            let mut s = 0.0;
            for term in &q {
                let f = d.3.iter().filter(|w| *w == term || (term.len() > 4 && w.starts_with(term.as_str()))).count() as f64;
                if f == 0.0 {
                    continue;
                }
                let dfi = *df.get(term.as_str()).unwrap_or(&0) as f64;
                let idf = ((n - dfi + 0.5) / (dfi + 0.5) + 1.0).ln();
                s += idf * f * (k1 + 1.0) / (f + k1 * (1.0 - b + b * largo / prom.max(1.0)));
            }
            (s, i)
        })
        .filter(|(s, _)| *s > 0.0)
        .collect();
    puntos.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let res: Vec<Value> = puntos
        .into_iter()
        .take(max)
        .map(|(s, i)| {
            let d = &docs[i];
            json!({"path": d.0, "where": d.1, "score": (s * 100.0).round() / 100.0, "text": d.2.chars().take(1800).collect::<String>()})
        })
        .collect();
    Ok(json!({"query": consulta, "results": res, "parts_searched": docs.len()}))
}

pub fn read(args: &Value) -> Result<Value> {
    let carpeta = args.get("folder").and_then(|v| v.as_str()).unwrap_or("");
    let ruta = args.get("path").and_then(|v| v.as_str()).unwrap_or("").replace('\\', "/");
    let desde = args.get("from").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
    let hasta = args.get("to").and_then(|v| v.as_u64()).map(|x| x as usize);
    let (_, lista, _) = escanear(carpeta)?;
    let bajo = ruta.to_lowercase();
    let Some((rel, _, l)) = lista.iter().find(|(r, _, _)| r.to_lowercase() == bajo).or_else(|| lista.iter().find(|(r, _, _)| r.to_lowercase().ends_with(&bajo) || r.to_lowercase().contains(&bajo))) else {
        return malo(format!("no está «{ruta}» en la carpeta; usa knowledge_scan para ver los archivos"));
    };
    let hasta = hasta.unwrap_or(l.partes.len()).min(l.partes.len());
    let mut texto = String::new();
    for (u, t) in l.partes.iter().skip(desde - 1).take(hasta.saturating_sub(desde - 1)) {
        texto.push_str(&format!("[{u}]\n{}\n\n", t.trim()));
        if texto.len() > 80_000 {
            texto.push_str("[… sigue: pide las partes siguientes con from]\n");
            break;
        }
    }
    let mut o = json!({"path": rel, "kind": l.tipo, "parts": l.partes.len(), "from": desde, "to": hasta, "text": texto});
    if let Some(n) = &l.nota {
        o["note"] = json!(n);
    }
    Ok(o)
}

fn tipo_imagen(nombre: &str) -> Option<&'static str> {
    match extension(Path::new(nombre)).as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// Para que el modelo «vea» el material: las imágenes de una diapositiva (.pptx), un PDF
/// completo (también los escaneados) o un archivo de imagen. `{folder, path, part?}`.
pub fn view(args: &Value) -> Result<Value> {
    let carpeta = args.get("folder").and_then(|v| v.as_str()).unwrap_or("");
    let ruta = args.get("path").and_then(|v| v.as_str()).unwrap_or("").replace('\\', "/");
    let parte = args.get("part").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
    let (raiz, lista, _) = escanear(carpeta)?;
    let bajo = ruta.to_lowercase();
    let Some((rel, len, l)) = lista.iter().find(|(r, _, _)| r.to_lowercase() == bajo).or_else(|| lista.iter().find(|(r, _, _)| r.to_lowercase().ends_with(&bajo) || r.to_lowercase().contains(&bajo))) else {
        return malo(format!("no está «{ruta}» en la carpeta"));
    };
    let p = raiz.join(rel);
    let ext = extension(&p);
    let b64 = |b: &[u8]| iaqsb_render::base64(b);
    if let Some(mt) = tipo_imagen(rel) {
        if *len > 4_500_000 {
            return malo("la imagen pesa más de 4.5 MB");
        }
        let b = std::fs::read(&p).map_err(|e| ApiError::BadInput(e.to_string()))?;
        return Ok(json!({"path": rel, "images": [{"media_type": mt, "base64": b64(&b), "name": rel}], "text": ""}));
    }
    if ext == "pdf" {
        if *len > 20_000_000 {
            return malo("el PDF pesa más de 20 MB: divídelo o adjunta solo las páginas que necesitas");
        }
        let b = std::fs::read(&p).map_err(|e| ApiError::BadInput(e.to_string()))?;
        return Ok(json!({"path": rel, "pdf_base64": b64(&b), "pages": l.partes.len(), "text": texto_de(l).chars().take(20_000).collect::<String>()}));
    }
    if ext == "pptx" || ext == "pptm" {
        let b = std::fs::read(&p).map_err(|e| ApiError::BadInput(e.to_string()))?;
        let entradas = iaqsb_core::zip::read(&b).map_err(ApiError::BadInput)?;
        let mapa: HashMap<&str, &[u8]> = entradas.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
        let rels = mapa.get(format!("ppt/slides/_rels/slide{parte}.xml.rels").as_str()).map(|d| String::from_utf8_lossy(d).to_string()).unwrap_or_default();
        if rels.is_empty() && !mapa.contains_key(format!("ppt/slides/slide{parte}.xml").as_str()) {
            return malo(format!("{rel} no tiene la diapositiva {parte}"));
        }
        let mut imagenes = vec![];
        let mut omitidas = vec![];
        for rel_ in rels.split("<Relationship ").skip(1) {
            let attr = |k: &str| rel_.split(&format!("{k}=\"")).nth(1).and_then(|x| x.split('"').next()).unwrap_or("").to_string();
            if !attr("Type").ends_with("/image") {
                continue;
            }
            let destino = attr("Target");
            let nombre = format!("ppt/{}", destino.trim_start_matches("../").trim_start_matches("/ppt/"));
            let Some(d) = mapa.get(nombre.as_str()) else { continue };
            match tipo_imagen(&nombre) {
                Some(mt) if d.len() >= 3_000 && d.len() <= 4_500_000 && imagenes.len() < 6 => {
                    if !imagenes.iter().any(|x: &Value| x["name"] == nombre) {
                        imagenes.push(json!({"media_type": mt, "base64": b64(d), "name": nombre}));
                    }
                }
                Some(_) => {}
                None => omitidas.push(nombre),
            }
        }
        let texto = l.partes.get(parte - 1).map(|(_, t)| t.clone()).unwrap_or_default();
        return Ok(json!({"path": rel, "slide": parte, "slides": l.partes.len(), "text": texto, "images": imagenes, "skipped": omitidas}));
    }
    malo(format!("{rel}: solo se pueden ver diapositivas (.pptx), PDF e imágenes; lee el texto con knowledge_read"))
}
