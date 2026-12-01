//! JOB: lo de la clase de programación de la producción (una máquina, montajes,
//! flujo, paralelas, taller flexible, cuello de botella móvil, óptimos y LEKIN).

use iaqsb_core::Module;
use iaqsb_modules::job::JobMod;
use serde_json::{json, Value};

fn ex(name: &str) -> Value {
    Module::examples(&JobMod).into_iter().find(|(n, _)| n == name).unwrap().1
}
fn f(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

#[test]
fn una_maquina_como_en_clase() {
    // hoja «solución ejemplo máquina sola»: SPT 96, MS 54, óptimo 47
    let m = ex("una_maquina_tardanza");
    let tt = |o: Value| f(&Module::solve(&JobMod, &m, &o).unwrap().data["measures"]["tt"]);
    assert_eq!(tt(json!({"rule": "spt", "criterion": "tt"})), 96.0);
    assert_eq!(tt(json!({"rule": "slack", "criterion": "tt"})), 54.0);
    assert_eq!(tt(json!({"rule": "fcfs", "criterion": "tt"})), 99.0);
    assert_eq!(tt(json!({"rule": "lpt", "criterion": "tt"})), 152.0);
    let opt = Module::solve(&JobMod, &m, &json!({"machine_method": "optimal", "criterion": "tt"})).unwrap();
    assert_eq!(f(&opt.data["measures"]["tt"]), 47.0);
    assert_eq!(opt.data["optimal"], true);
    assert_eq!(opt.data["sequence"], json!(["1", "4", "5", "6", "3", "2", "7", "8"]));
    // la comparación trae el óptimo
    let all = Module::solve(&JobMod, &m, &json!({"machine_method": "all_rules", "criterion": "tt"})).unwrap();
    assert!(all.data["comparison"].as_array().unwrap().iter().any(|c| c["method"].as_str().unwrap().starts_with("Óptimo") && c["value"] == 47.0));
}

#[test]
fn montajes_agente_viajero() {
    let m = ex("montajes_cinco_pedidos");
    let abierto = Module::solve(&JobMod, &m, &json!({"machine_method": "optimal", "criterion": "tst"})).unwrap();
    assert_eq!(f(&abierto.data["measures"]["tst"]), 64.0);
    // la hoja «solución tmds» vuelve al primer pedido: 97
    let ciclico = Module::solve(&JobMod, &m, &json!({"machine_method": "optimal", "criterion": "tst", "cyclic": true})).unwrap();
    assert_eq!(f(&ciclico.data["measures"]["tst"]), 97.0);
    // ninguna regla le gana al óptimo
    for r in ["sst", "atc", "spt", "fcfs"] {
        let v = f(&Module::solve(&JobMod, &m, &json!({"rule": r, "criterion": "tst"})).unwrap().data["measures"]["tst"]);
        assert!(v >= 64.0, "{r}: {v}");
    }
}

#[test]
fn flujo_cds_y_optimo_de_permutacion() {
    let m = ex("flujo_cuatro_maquinas");
    let cds = Module::solve(&JobMod, &m, &json!({"flow_method": "cds"})).unwrap();
    assert_eq!(f(&cds.data["measures"]["cmax"]), 46.0);
    let opt = Module::solve(&JobMod, &m, &json!({"flow_method": "enumeration"})).unwrap();
    assert_eq!(f(&opt.data["measures"]["cmax"]), 46.0);
    assert_eq!(opt.data["optimal"], true);
    // el óptimo de tardanza no pierde contra ninguna heurística
    let mut m2 = ex("flujo_cinco_maquinas");
    for (j, job) in m2["jobs"].as_array_mut().unwrap().iter_mut().enumerate() {
        job["due"] = json!(20.0 + 7.0 * j as f64);
    }
    let bb = f(&Module::solve(&JobMod, &m2, &json!({"flow_method": "enumeration", "criterion": "tt"})).unwrap().data["measures"]["tt"]);
    let best = ["cds", "neh", "palmer", "random"]
        .iter()
        .map(|h| f(&Module::solve(&JobMod, &m2, &json!({"flow_method": h, "criterion": "tt", "schedules": 5000})).unwrap().data["measures"]["tt"]))
        .fold(f64::INFINITY, f64::min);
    assert!(bb <= best + 1e-9, "{bb} > {best}");
}

#[test]
fn paralelas_y_taller_flexible() {
    let m = ex("paralelas_tres_maquinas");
    let opt = f(&Module::solve(&JobMod, &m, &json!({"machine_method": "optimal"})).unwrap().data["measures"]["cmax"]);
    for o in [json!({}), json!({"assign": "fastest"}), json!({"assign": "earliest_finish", "rule": "lpt"}), json!({"machine_method": "all_rules"})] {
        let r = Module::solve(&JobMod, &m, &o).unwrap();
        assert!(f(&r.data["measures"]["cmax"]) >= opt - 1e-9, "{o}");
        // J1 no puede ir a M3
        let j1 = r.data["schedule"].as_array().unwrap().iter().find(|s| s["job"] == "J1").unwrap();
        assert_ne!(j1["operations"][0]["machine"], "M3");
    }
    let t = ex("taller_flexible");
    let r = Module::solve(&JobMod, &t, &json!({"shop_method": "optimal"})).unwrap();
    assert_eq!(r.data["optimal"], true);
    let rules = f(&Module::solve(&JobMod, &t, &json!({"shop_method": "all_rules"})).unwrap().data["measures"]["cmax"]);
    assert!(f(&r.data["measures"]["cmax"]) <= rules);
    // dos tornos: hay operaciones en Torno.1 y en Torno.2
    let machines: Vec<String> = r.data["schedule"].as_array().unwrap().iter().flat_map(|s| s["operations"].as_array().unwrap().iter().map(|o| o["machine"].as_str().unwrap().to_string())).collect();
    assert!(machines.iter().any(|x| x == "Torno.1") && machines.iter().any(|x| x == "Torno.2"));
}

#[test]
fn taller_cuello_de_botella_y_optimo() {
    let m = ex("taller_cuatro_trabajos");
    let opt = Module::solve(&JobMod, &m, &json!({"shop_method": "optimal"})).unwrap();
    assert_eq!(opt.data["optimal"], true);
    let c = f(&opt.data["measures"]["cmax"]);
    let sb = f(&Module::solve(&JobMod, &m, &json!({"shop_method": "shifting_bottleneck"})).unwrap().data["measures"]["cmax"]);
    assert!(sb >= c);
    for crit in ["twt", "tmax", "nt", "mf"] {
        let o = Module::solve(&JobMod, &m, &json!({"shop_method": "optimal", "criterion": crit})).unwrap();
        let all = Module::solve(&JobMod, &m, &json!({"shop_method": "all_rules", "criterion": crit})).unwrap();
        assert!(f(&o.data["measures"][crit]) <= f(&all.data["measures"][crit]) + 1e-6, "{crit}");
    }
}

#[test]
fn archivos_de_lekin() {
    // MT06 de Fisher y Thompson, como lo trae LEKIN: el óptimo conocido es 55
    let mut txt = String::from("Shop:               Job\n");
    let rows = [
        [(3, 1), (1, 3), (2, 6), (4, 7), (6, 3), (5, 6)],
        [(2, 8), (3, 5), (5, 10), (6, 10), (1, 10), (4, 4)],
        [(3, 5), (4, 4), (6, 8), (1, 9), (2, 1), (5, 7)],
        [(2, 5), (1, 5), (3, 5), (4, 3), (5, 8), (6, 9)],
        [(3, 9), (2, 3), (5, 5), (6, 4), (1, 3), (4, 1)],
        [(2, 3), (4, 3), (6, 9), (1, 10), (5, 4), (3, 1)],
    ];
    for (j, r) in rows.iter().enumerate() {
        txt += &format!("Job:                J0{}\n  Release:            0\n  Due:                0\n  Weight:             1\n", j + 1);
        for (m, p) in r {
            txt += &format!("  Oper:               W0{m};{p};A\n");
        }
    }
    let model = Module::read_file(&JobMod, txt.as_bytes()).unwrap();
    assert_eq!(model["problem_type"], "job_shop");
    let r = Module::solve(&JobMod, &model, &json!({"shop_method": "optimal"})).unwrap();
    assert_eq!(f(&r.data["measures"]["cmax"]), 55.0);
    // una máquina con montajes por estado
    let one = "Shop:               Single\nJob:                J01\n  Oper:               W01;4;A\nJob:                J02\n  Oper:               W01;3;B\nOrdinary:\nWorkcenter:         W01\n  Setup:              A;B;2 B;A;5\n";
    let m1 = Module::read_file(&JobMod, one.as_bytes()).unwrap();
    assert_eq!(m1["problem_type"], "single_machine");
    assert_eq!(m1["setups"], json!([[null, 2.0], [5.0, null]]));
}
