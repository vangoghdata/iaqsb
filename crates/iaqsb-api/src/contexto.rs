//! Paquete de contexto para crear cursos con una IA en la web (Claude, ChatGPT,
//! Gemini…): un solo archivo Markdown con las instrucciones para la IA, el
//! formato de los cursos y de las guías, y la biblioteca de módulos de Nativo
//! (tipos de problema, opciones y un modelo de ejemplo de cada uno), para que
//! la IA arme un curso que Nativo abra sin cambios.

use crate::{cursos, generic, MODULES, VERSION};
use serde_json::{json, Value};
use std::fmt::Write;

const INSTRUCCIONES: &str = r#"## Para la IA: qué hacer con este archivo

Vas a ayudar a crear un **curso de Nativo**: un paquete de temas que el profesor o el estudiante instala en la app de escritorio Nativo y usa como módulos (lecciones, una guía con historia y bibliografía, calculadoras en Python o R y modelos de optimización). Nativo no está conectado a esta conversación: tu trabajo es entregar los archivos del curso con el formato exacto de abajo; la persona los abre en Nativo, que los revisa y los prueba.

Sigue estos pasos:

1. **Entiende el pedido.** Pregunta la materia, el nivel, el idioma y qué material hay (diapositivas, libros, apuntes, programas, ejercicios). Si te adjuntan material, léelo completo.
2. **Divide la materia en temas.** Un curso como «Producción y logística» tiene temas como MRP, series de tiempo e inventarios. Propón la lista de temas y espera a que la persona la apruebe antes de escribir todo.
3. **Reutiliza antes de escribir.** Para cada tema mira la biblioteca de módulos de Nativo (más abajo). Si un módulo ya calcula el tema, haz un tema `"tipo": "modulo"` con `"base": "<id>"`: usa la pantalla, el motor, el paso a paso y la guía del módulo, y tú solo pones las lecciones, los ejemplos (modelos de ese módulo, en `ejemplos/`) y una `guia.json` con los campos que cambian. Si el curso usa otra fórmula, agrega un `ajuste` en Python o R. Solo escribe un tema nuevo (lección, calculadora en Python o R, o modelo) si ningún módulo lo cubre.
4. **Escribe los ejemplos con la forma exacta de los modelos.** Para un tema basado en un módulo, copia la estructura del modelo de ejemplo de ese módulo (está abajo) y cambia los datos. No inventes campos.
5. **Verifica los números.** Si puedes ejecutar código, corre los cálculos de cada ejemplo (y los `calcular.py`) y compara con lo que dice el material. Si no puedes, dilo y marca en la lección lo que hay que comprobar.
6. **Entrega el curso.** Lo mejor es un archivo **.zip** con `curso.json` en la raíz (no dentro de otra carpeta) y la estructura de carpetas de abajo; la persona lo abre en Nativo con «Crear un curso» → «Abrir un .ncourse o un .zip». Si no puedes crear archivos, escribe cada archivo en su propio bloque de código con la ruta como título (por ejemplo `temas/mrp/tema.json`) y explica a la persona cómo guardarlos en una carpeta y comprimirla.
7. **Corrige con lo que diga Nativo.** Al abrir el curso, Nativo lo revisa. Si la persona te pega los errores («Copiar para la IA»), corrige solo esos archivos y entrega de nuevo el paquete completo.

Reglas:

- Escribe con tus propias palabras: resume y explica el material, no copies párrafos de libros ni de diapositivas. Los datos de los ejercicios sí se pueden usar, citando de dónde salen.
- **Nunca inventes referencias.** Cada fuente va en `fuentes.json` con lo que sepas de ella; si dudas de un dato (año, editorial, DOI), ponle `"verificada": false`.
- `guia.json` usa solo los campos del formato de Guíame (abajo); Nativo rechaza los campos inventados.
- Los ids de curso y de tema van en minúsculas, sin tildes y con guiones (`produccion-y-logistica`, `mrp`). El id de `tema.json` es el nombre de su carpeta.
- En las calculadoras, las librerías que no vienen con Python o R se declaran en `calculo.paquetes`; el código no puede usar la red ni archivos fuera de la carpeta del tema. Código en Rust no corre dentro de un curso: lo que necesita esa velocidad ya está en los módulos de Nativo.
- Un tema `"tipo": "modulo"` no puede tener `"base": "lp"`: para optimización usa un tema `"tipo": "modelo"` con el lenguaje algebraico de Nativo.
"#;

const PERSONA: &str = r#"## Para la persona: cómo usar este archivo

1. En Claude (claude.ai) crea un **proyecto** y sube este archivo a su conocimiento; en ChatGPT crea un **GPT** o un **proyecto** y súbelo como archivo. También puedes adjuntarlo al inicio de una conversación.
2. Adjunta tu material (diapositivas, PDF, ejercicios) y pide el curso, por ejemplo: «Arma un curso de Nativo de Producción y logística con estas diapositivas».
3. Cuando la IA entregue el .zip, ábrelo en Nativo: «Crear un curso» → «Abrir un .ncourse o un .zip». Nativo lo revisa; con «Probar ejemplos» resuelve los ejemplos y con «Vista previa» lo ves como lo verán los estudiantes.
4. Si hay errores, usa «Copiar para la IA» y pégalos en la conversación. Al final, «Exportar .ncourse» deja el curso listo para compartir.
"#;

fn opciones(f: &Value) -> String {
    let mut s = format!("`{}` ({})", f["key"].as_str().unwrap_or(""), f["label"].as_str().unwrap_or(""));
    if let Some(o) = f["kind"]["options"].as_array() {
        let vals: Vec<String> = o.iter().filter_map(|x| x[0].as_str().map(|v| format!("`{v}`"))).collect();
        let _ = write!(s, ": {}", vals.join(", "));
    }
    if !f["default"].is_null() {
        let _ = write!(s, "; por defecto {}", f["default"]);
    }
    if let Some(c) = f["show_if"].as_array().filter(|c| !c.is_empty()) {
        let conds: Vec<String> = c.iter().map(|x| format!("{} = {}", x[0].as_str().unwrap_or(""), x[1].as_array().map(|v| v.iter().filter_map(|y| y.as_str()).collect::<Vec<_>>().join("|")).unwrap_or_default())).collect();
        let _ = write!(s, " (si {})", conds.join(" y "));
    }
    s
}

/// El archivo de contexto completo.
pub fn contexto() -> Value {
    let mut md = String::new();
    let _ = writeln!(md, "# Nativo: contexto para crear cursos con una IA\n");
    let _ = writeln!(md, "Nativo {VERSION} («Nativo» es un nombre provisional). Este archivo tiene todo lo que una IA necesita para crear un curso de Nativo sin tener la app: instrucciones, formato de los cursos y de las guías, y la biblioteca de módulos con un modelo de ejemplo de cada uno.\n");
    md += PERSONA;
    md += "\n";
    md += INSTRUCCIONES;
    md += "\n---\n\n# Formato de los cursos\n\n";
    md += cursos::FORMATO;
    md += "\n\n---\n\n# Formato de guia.json (el mismo de Guíame)\n\nEn un curso, las referencias pueden ser ids de la bibliografía de Nativo o de `fuentes.json` del curso; las reglas sobre `bibliografia.json` son para las guías de los módulos incluidos.\n\n";
    md += cursos::ESQUEMA_GUIA;
    md += "\n\n---\n\n# Biblioteca: módulos de Nativo\n\nCada módulo puede ser la base de un tema (`\"tipo\": \"modulo\"`, `\"base\": \"<id>\"`). Los ejemplos de un tema basado en un módulo son modelos de ese módulo, con la misma forma que el modelo de ejemplo: un objeto JSON con `name`, `problem_type` y los datos. Las opciones (método, criterio…) no van en el ejemplo: el estudiante las elige en la pantalla; menciónalas en la lección.\n\n";
    let mut n = 0;
    for m in MODULES {
        if m.id == "lp" {
            let _ = writeln!(md, "## `lp` · {}\n\n{}\n\nNo sirve como base de un tema: para un modelo de optimización haz un tema `\"tipo\": \"modelo\"` con el lenguaje algebraico de Nativo (ver el formato de los cursos).\n", m.name, m.solves);
            continue;
        }
        let Some(g) = generic(m.id) else { continue };
        n += 1;
        let spec = serde_json::to_value(g.spec()).unwrap_or(Value::Null);
        let _ = writeln!(md, "## `{}` · {}\n\n{}\n", m.id, m.name, m.solves);
        if let Some(pts) = spec["problem_types"].as_array() {
            let _ = writeln!(md, "Tipos de problema (`problem_type`):\n");
            for p in pts {
                let _ = writeln!(md, "- `{}`: {}. {}", p["id"].as_str().unwrap_or(""), p["label"].as_str().unwrap_or(""), p["description"].as_str().unwrap_or(""));
            }
            md += "\n";
        }
        if let Some(opts) = spec["options"].as_array().filter(|o| !o.is_empty()) {
            let _ = writeln!(md, "Opciones:\n");
            for f in opts {
                let _ = writeln!(md, "- {}", opciones(f));
            }
            md += "\n";
        }
        let exs = g.examples();
        if !exs.is_empty() {
            let _ = writeln!(md, "Ejemplos que trae: {}.\n", exs.iter().map(|e| format!("`{}`", e.0)).collect::<Vec<_>>().join(", "));
            // un ejemplo por tipo de problema, para que se vea la forma de cada uno
            let mut vistos: Vec<String> = vec![];
            for (name, model) in &exs {
                let pt = model["problem_type"].as_str().unwrap_or("").to_string();
                if vistos.contains(&pt) {
                    continue;
                }
                vistos.push(pt.clone());
                let txt = serde_json::to_string(model).unwrap_or_default();
                if txt.len() > 6000 {
                    continue;
                }
                let _ = writeln!(md, "Modelo de ejemplo `{name}`{}:\n\n```json\n{txt}\n```\n", if pt.is_empty() { String::new() } else { format!(" (`{pt}`)") });
            }
        }
    }
    json!({"content": md, "nombre": "nativo-contexto-cursos.md", "modulos": n, "bytes": md.len()})
}
