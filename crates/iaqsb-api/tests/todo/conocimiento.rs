//! Carpeta del curso del asistente: leer, buscar, leer partes y ver diapositivas.

use iaqsb_api::call;
use serde_json::json;

fn carpeta() -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("iaqsb-conocimiento-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("sub")).unwrap();
    // presentación: texto en la diapositiva, en un diagrama SmartArt y una imagen
    let mut z = iaqsb_core::zip::ZipWriter::new();
    z.add("ppt/slides/slide1.xml", br#"<p:sld><a:p><a:r><a:t>Teor&#237;a de restricciones</a:t></a:r></a:p></p:sld>"#);
    z.add("ppt/slides/slide2.xml", br#"<p:sld><a:p><a:r><a:t>Medidas de las operaciones</a:t></a:r></a:p></p:sld>"#);
    z.add(
        "ppt/slides/_rels/slide2.xml.rels",
        br#"<Relationships><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramData" Target="../diagrams/data1.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image1.png"/></Relationships>"#,
    );
    z.add("ppt/diagrams/data1.xml", br#"<dgm:dataModel><a:p><a:r><a:t>Throughput</a:t></a:r></a:p><a:p><a:r><a:t>Inventario</a:t></a:r></a:p></dgm:dataModel>"#);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.resize(4_000, 0);
    z.add("ppt/media/image1.png", &png);
    std::fs::write(d.join("TOC.pptx"), z.finish()).unwrap();
    std::fs::write(d.join("sub/notas.md"), "# Kanban\n\nEl número de contenedores es k = D·L·(1+S)/C, redondeado hacia arriba.\n").unwrap();
    std::fs::write(d.join("programa.exe"), b"MZ").unwrap();
    d
}

#[test]
fn lee_busca_y_muestra_el_material_de_un_curso() {
    let d = carpeta();
    let f = d.to_string_lossy().to_string();

    let r = call("knowledge_scan", json!({"folder": f, "include_text": true})).unwrap();
    let files = r["files"].as_array().unwrap();
    let toc = files.iter().find(|x| x["path"] == "TOC.pptx").unwrap();
    assert_eq!(toc["kind"], "presentación");
    assert_eq!(toc["parts"], 2);
    let t = toc["text"].as_str().unwrap();
    // el texto del SmartArt queda con su diapositiva
    assert!(t.contains("[Diapositiva 2]") && t.contains("Throughput") && t.contains("Inventario"), "{t}");
    let notas = files.iter().find(|x| x["path"] == "sub/notas.md").unwrap();
    assert_eq!(notas["kind"], "notas");
    let exe = files.iter().find(|x| x["path"] == "programa.exe").unwrap();
    assert_eq!(exe["chars"], 0);
    assert!(exe["note"].as_str().unwrap().contains("programa"));

    // búsqueda sin tildes ni mayúsculas
    let r = call("knowledge_search", json!({"folder": f, "query": "numero de contenedores kanban"})).unwrap();
    assert_eq!(r["results"][0]["path"], "sub/notas.md");
    let r = call("knowledge_search", json!({"folder": f, "query": "throughput"})).unwrap();
    assert_eq!(r["results"][0]["where"], "Diapositiva 2");

    // leer unas partes
    let r = call("knowledge_read", json!({"folder": f, "path": "toc.pptx", "from": 2, "to": 2})).unwrap();
    let t = r["text"].as_str().unwrap();
    assert!(t.contains("Medidas de las operaciones") && !t.contains("restricciones"), "{t}");

    // ver la diapositiva: sus imágenes
    let r = call("knowledge_view", json!({"folder": f, "path": "TOC.pptx", "part": 2})).unwrap();
    assert_eq!(r["images"].as_array().unwrap().len(), 1);
    assert_eq!(r["images"][0]["media_type"], "image/png");

    // carpeta que no existe
    assert!(call("knowledge_scan", json!({"folder": d.join("no-existe").to_string_lossy()})).is_err());
    let _ = std::fs::remove_dir_all(&d);
}
