//! TOC: throughput, cuello de botella, mezcla de productos y kanban.

use iaqsb_core::Module;
use iaqsb_modules::toc::Toc;
use serde_json::{json, Value};

fn ex(name: &str) -> Value {
    Module::examples(&Toc).into_iter().find(|(n, _)| n == name).unwrap().1
}

#[test]
fn p_y_q() {
    let r = Module::solve(&Toc, &ex("p_y_q"), &Value::Null).unwrap();
    assert_eq!(r.data["bottleneck"], "B");
    assert_eq!(r.data["toc_plan"], json!([100.0, 30.0]));
    assert_eq!(r.data["traditional_plan"], json!([60.0, 50.0]));
    assert_eq!(r.data["net_profit"]["toc"], 300.0);
    assert_eq!(r.data["net_profit"]["traditional"], -300.0);
    assert_eq!(r.data["net_profit"]["optimal"], 300.0);
    assert_eq!(r.data["shadow_price"], 2.0);
}

#[test]
fn throughput_de_un_producto() {
    let m = json!({"name": "x", "problem_type": "mezcla", "products": [{"name": "Silla", "price": 500, "raw_material": 120, "labor": 90, "overhead": 40}], "resources": [{"name": "Pintura"}], "times": [[2.5]]});
    let r = Module::solve(&Toc, &m, &Value::Null).unwrap();
    assert_eq!(r.data["throughput"], json!([380.0]));
    assert!(r.headline.contains("152"), "{}", r.headline);
}

#[test]
fn kanban() {
    let r = Module::solve(&Toc, &ex("kanban_clase"), &Value::Null).unwrap();
    assert_eq!(r.data["items"][0]["containers"], 4.0);
    assert_eq!(r.data["items"][0]["raw"], 3.52);
    let m = json!({"name": "k", "problem_type": "kanban", "items": [{"name": "a", "demand": 8, "lead_time": 4, "safety": 10, "container": 10}]});
    assert_eq!(Module::solve(&Toc, &m, &Value::Null).unwrap().data["items"][0]["containers"], 4.0);
}
