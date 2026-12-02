//! El libro de Excel con el modelo de Solver (como las hojas del curso) y, si se
//! pide con IAQSB_PROBAR_EXCEL=1 en Windows con Excel, resolverlo con el Solver de Excel.

use iaqsb_api as api;
use serde_json::{json, Value};

fn ejemplo(m: &str, n: &str) -> Value {
    api::examples().into_iter().find(|e| e.0 == m && e.1 == n).unwrap().2
}

fn libro(module: &str, model: Value, options: Value) -> (String, Vec<api::core::xlsx::Sheet>) {
    let r = api::call("excel_solver_book", json!({"module": module, "model": model, "options": options})).unwrap();
    let b = api::base64_decode(r["base64"].as_str().unwrap()).unwrap();
    let z = api::core::zip::read(&b).unwrap();
    let wb = String::from_utf8(z.iter().find(|e| e.0 == "xl/workbook.xml").unwrap().1.clone()).unwrap();
    (wb, api::core::xlsx::read(&b).unwrap())
}

fn nombre(wb: &str, k: &str) -> String {
    let i = wb.find(&format!("name=\"{k}\"")).unwrap_or_else(|| panic!("falta {k}"));
    let a = wb[i..].find('>').unwrap() + i + 1;
    let b = wb[a..].find('<').unwrap() + a;
    wb[a..b].replace("&quot;", "\"")
}

#[test]
fn secuencia_como_en_clase() {
    // ΣT de una máquina: motor Evolutionary, orden con AllDifferent, entero, entre 1 y n
    let (wb, hojas) = libro("job", ejemplo("job", "una_maquina_tardanza"), json!({"criterion": "tt", "machine_method": "optimal"}));
    assert_eq!(nombre(&wb, "solver_eng"), "3");
    assert_eq!(nombre(&wb, "solver_typ"), "2");
    assert_eq!(nombre(&wb, "solver_adj"), "'Solver'!$B$2:$B$9");
    assert_eq!(nombre(&wb, "solver_rel2"), "6");
    assert_eq!(nombre(&wb, "solver_rhs2"), "\"AllDifferent\"");
    assert_eq!(nombre(&wb, "solver_rhs1"), "8");
    assert!(wb.contains("fullCalcOnLoad"));
    // las celdas de decisión traen el óptimo de Nativo (1-4-5-6-3-2-7-8)
    let sh = hojas.iter().find(|s| s.name == "Solver").unwrap();
    let orden: Vec<f64> = (1..=8).map(|r| sh.cell(r, 1).num().unwrap()).collect();
    assert_eq!(orden, vec![1.0, 4.0, 5.0, 6.0, 3.0, 2.0, 7.0, 8.0]);
    // montajes cíclicos y flujo también
    let (wb, _) = libro("job", ejemplo("job", "montajes_cinco_pedidos"), json!({"criterion": "tst", "cyclic": true}));
    assert_eq!(nombre(&wb, "solver_eng"), "3");
    let (wb, _) = libro("job", ejemplo("job", "flujo_cuatro_maquinas"), json!({"criterion": "cmax"}));
    assert_eq!(nombre(&wb, "solver_num"), "4");
    // el taller no tiene libro de Solver: lo dice
    assert!(api::call("excel_solver_book", json!({"module": "job", "model": ejemplo("job", "taller_cuatro_trabajos")})).is_err());
}

#[test]
fn lineal_transporte_y_asignacion_con_simplex() {
    let (wb, hojas) = libro("lp", ejemplo("lp", "wyndor"), Value::Null);
    assert_eq!(nombre(&wb, "solver_eng"), "2");
    assert_eq!(nombre(&wb, "solver_typ"), "1");
    let sh = hojas.iter().find(|s| s.name == "Modelo").unwrap();
    assert_eq!((sh.cell(1, 1).num(), sh.cell(1, 2).num()), (Some(2.0), Some(6.0)));
    let (wb, hojas) = libro("net", ejemplo("net", "transporte"), Value::Null);
    assert_eq!(nombre(&wb, "solver_eng"), "2");
    let sh = hojas.iter().find(|s| s.name == "Modelo").unwrap();
    let total: f64 = (0..3).flat_map(|i| (0..4).map(move |j| (i, j))).map(|(i, j)| sh.cell(6 + i, 1 + j).num().unwrap_or(0.0)).sum();
    assert_eq!(total, 125.0);
    let (wb, _) = libro("net", ejemplo("net", "asignacion"), Value::Null);
    assert_eq!(nombre(&wb, "solver_eng"), "2");
}

#[test]
fn secuencia_propia() {
    let r = api::solve("job", ejemplo("job", "una_maquina_tardanza"), Some(json!({"criterion": "tt", "sequence": "1, 4, 5, 6, 3, 2, 7, 8"}))).unwrap();
    assert_eq!(r["data"]["measures"]["tt"], 47.0);
    assert!(api::solve("job", ejemplo("job", "una_maquina_tardanza"), Some(json!({"sequence": "1, 4"}))).is_err());
}

#[test]
fn con_el_solver_de_excel() {
    if std::env::var("IAQSB_PROBAR_EXCEL").ok().as_deref() != Some("1") {
        return;
    }
    let r = api::call("excel_solver_run", json!({"module": "lp", "model": ejemplo("lp", "wyndor")})).unwrap();
    assert_eq!(r["excel_objective"], 36.0);
    let r = api::call("excel_solver_run", json!({"module": "job", "model": ejemplo("job", "flujo_cuatro_maquinas"), "options": {"criterion": "cmax"}})).unwrap();
    assert_eq!(r["excel_objective"], 46.0);
    assert_eq!(r["report"]["data"]["measures"]["cmax"], 46.0);
}
