//! Excel y su Solver: para las materias que se trabajan en Excel, Nativo arma el
//! libro como en clase (datos, celdas de decisión resaltadas, fórmulas y la celda
//! objetivo) con el modelo de Solver ya cargado en los nombres ocultos de la hoja
//! (`solver_opt`, `solver_adj`, `solver_lhs1`…, igual que los guarda Excel), y en
//! Windows con Excel instalado lo resuelve con el Solver de Excel para comparar.
//!
//! - Secuenciación (una máquina, con montajes, flujo): motor Evolutionary, el
//!   orden con «AllDifferent», entero, entre 1 y n, como en las hojas del curso.
//! - Programación lineal y entera, transporte, asignación y los modelos que dan
//!   `lp_model`: motor Simplex LP.

use crate::{ApiError, Result};
use iaqsb_core::xlsx::{self, col_name, Cell, Sheet};
use serde_json::{json, Value};

/// Modelo de Solver de una hoja.
pub struct ModeloSolver {
    pub objetivo: String,
    pub maximizar: bool,
    pub variables: String,
    /// (celdas, relación, lado derecho). Relación: 1 ≤, 2 =, 3 ≥, 4 entero, 5 binario, 6 todos distintos.
    pub restricciones: Vec<(String, u8, String)>,
    /// 1 GRG Nonlinear, 2 Simplex LP, 3 Evolutionary.
    pub motor: u8,
    pub no_negativas: bool,
    /// Segundos como máximo.
    pub tiempo: u32,
}

impl ModeloSolver {
    fn nombres(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = vec![
            ("solver_opt".into(), self.objetivo.clone()),
            ("solver_typ".into(), if self.maximizar { "1" } else { "2" }.into()),
            ("solver_val".into(), "0".into()),
            ("solver_adj".into(), self.variables.clone()),
            ("solver_num".into(), self.restricciones.len().to_string()),
            ("solver_eng".into(), self.motor.to_string()),
            ("solver_neg".into(), if self.no_negativas { "1" } else { "2" }.into()),
            ("solver_ver".into(), "3".into()),
            ("solver_tim".into(), self.tiempo.to_string()),
        ];
        // el resto, con los valores que Excel pone por defecto (los de las hojas del curso)
        for (k, x) in [
            ("solver_cvg", "0.0001"),
            ("solver_drv", "1"),
            ("solver_est", "1"),
            ("solver_itr", "2147483647"),
            ("solver_mip", "2147483647"),
            ("solver_mni", "30"),
            ("solver_mrt", "0.075"),
            ("solver_msl", "2"),
            ("solver_nod", "2147483647"),
            ("solver_nwt", "1"),
            ("solver_pre", "0.000001"),
            ("solver_rbv", "1"),
            ("solver_rlx", "2"),
            ("solver_scl", "1"),
            ("solver_sho", "2"),
            ("solver_ssz", "100"),
            ("solver_tol", "0"),
        ] {
            v.push((k.into(), x.into()));
        }
        for (i, (l, r, d)) in self.restricciones.iter().enumerate() {
            v.push((format!("solver_lhs{}", i + 1), l.clone()));
            v.push((format!("solver_rel{}", i + 1), r.to_string()));
            v.push((format!("solver_rhs{}", i + 1), d.clone()));
        }
        v
    }
}

/// Libro listo: los bytes, la hoja donde está el modelo y cómo leer la solución.
pub struct Libro {
    pub bytes: Vec<u8>,
    pub hoja: String,
    pub motor: u8,
    /// Celdas de decisión (fila, columna) en la hoja del modelo y su nombre.
    pub celdas: Vec<(usize, usize, String)>,
    /// Celda del objetivo (fila, columna).
    pub objetivo: (usize, usize),
    /// Qué hay en las celdas: «secuencia» (número de trabajo por posición) o «valores».
    pub tipo: &'static str,
    pub nombres_trabajos: Vec<String>,
    pub nota: String,
}

fn a1(hoja: &str, r: usize, c: usize) -> String {
    format!("'{hoja}'!${}${}", col_name(c), r + 1)
}
fn rango(hoja: &str, r1: usize, c1: usize, r2: usize, c2: usize) -> String {
    format!("'{hoja}'!${}${}:${}${}", col_name(c1), r1 + 1, col_name(c2), r2 + 1)
}
fn rel(r: usize, c: usize) -> String {
    format!("{}{}", col_name(c), r + 1)
}
fn abs(r: usize, c: usize) -> String {
    format!("${}${}", col_name(c), r + 1)
}
fn put(sh: &mut Sheet, r: usize, c: usize, v: Cell) {
    while sh.rows.len() <= r {
        sh.rows.push(vec![]);
    }
    let row = &mut sh.rows[r];
    while row.len() <= c {
        row.push(Cell::Empty);
    }
    row[c] = v;
}
fn f(s: String) -> Cell {
    Cell::Formula(s)
}
fn bad<T>(m: impl Into<String>) -> Result<T> {
    Err(ApiError::BadInput(m.into()))
}

// ------------------------------------------------------------------ secuenciación

/// Libro de secuenciación (una máquina, con montajes o flujo) como en las hojas del curso.
pub fn libro_secuencia(model: &Value, options: &Value, inicio: &[usize]) -> Result<Libro> {
    let pt = model["problem_type"].as_str().unwrap_or("");
    let jobs = model["jobs"].as_array().cloned().unwrap_or_default();
    let n = jobs.len();
    if n == 0 {
        return bad("hacen falta trabajos");
    }
    let names: Vec<String> = jobs.iter().map(|j| j["name"].as_str().unwrap_or("").to_string()).collect();
    let crit = options["criterion"].as_str().unwrap_or("cmax").to_string();
    let cyclic = options["cyclic"].as_bool().unwrap_or(false);
    let machines: Vec<String> = match pt {
        "single_machine" => vec!["p".into()],
        "flow_shop" => {
            let ms = model["machines"].as_array().cloned().unwrap_or_default();
            if ms.iter().any(|m| m["count"].as_u64().unwrap_or(1) > 1) {
                return bad("el libro de Solver es para el flujo con una máquina por etapa");
            }
            ms.iter().map(|m| m["name"].as_str().unwrap_or("").to_string()).collect()
        }
        _ => return bad("el libro con el Solver de Excel está para una máquina (con o sin montajes) y el flujo; para el taller y las paralelas usa el óptimo de Nativo"),
    };
    let m = machines.len();
    let num = |v: &Value| v.as_f64();
    let p = |j: usize, k: usize| -> f64 {
        if pt == "single_machine" {
            num(&jobs[j]["process"]).or_else(|| model["times"][j][0].as_f64()).unwrap_or(0.0)
        } else {
            model["times"][j][k].as_f64().unwrap_or(0.0)
        }
    };
    let setups: Option<Vec<Vec<f64>>> = if pt == "single_machine" && model["setups"].as_array().map(|a| a.iter().any(|x| x.as_array().map(|r| r.iter().any(|c| c.as_f64().map(|v| v != 0.0).unwrap_or(false))).unwrap_or(false))).unwrap_or(false) {
        Some((0..n).map(|a| (0..n).map(|b| if a == b { 0.0 } else { model["setups"][a][b].as_f64().unwrap_or(0.0) }).collect()).collect())
    } else {
        None
    };

    // Hoja «Datos»: trabajo, tiempos, disponible, entrega, peso
    let dn = "Datos";
    let mut datos = Sheet::new(dn);
    datos.header_rows = 1;
    let mut h: Vec<Cell> = vec!["N°".into(), "Trabajo".into()];
    h.extend(machines.iter().map(|x| Cell::from(x.as_str())));
    h.extend(["Disponible", "Entrega", "Peso"].map(Cell::from));
    datos.rows.push(h);
    for j in 0..n {
        let mut r: Vec<Cell> = vec![Cell::Num((j + 1) as f64), names[j].clone().into()];
        r.extend((0..m).map(|k| Cell::Num(p(j, k))));
        r.push(Cell::Num(num(&jobs[j]["ready"]).unwrap_or(0.0)));
        r.push(num(&jobs[j]["due"]).map(Cell::Num).unwrap_or(Cell::Empty));
        r.push(Cell::Num(num(&jobs[j]["weight"]).unwrap_or(1.0)));
        datos.rows.push(r);
    }
    let last = n; // última fila de datos (0-based: 1..=n)
    let dcol = |k: usize| format!("{dn}!{}", format!("${}$2:${}${}", col_name(k), col_name(k), last + 1));
    let (c_r, c_d, c_w) = (2 + m, 3 + m, 4 + m);
    // matriz de montajes
    let mont0 = last + 3;
    if let Some(s) = &setups {
        put(&mut datos, mont0, 0, "Montajes (fila: anterior; columna: siguiente)".into());
        for b in 0..n {
            put(&mut datos, mont0 + 1, 1 + b, names[b].clone().into());
        }
        for a in 0..n {
            put(&mut datos, mont0 + 2 + a, 0, names[a].clone().into());
            for b in 0..n {
                put(&mut datos, mont0 + 2 + a, 1 + b, if a == b { Cell::Empty } else { Cell::Num(s[a][b]) });
            }
        }
    }
    let mont_rango = format!("{dn}!${}${}:${}${}", col_name(1), mont0 + 3, col_name(n), mont0 + 2 + n);

    // Hoja «Solver»: el orden (celdas de decisión) y los cálculos
    let sn = "Solver";
    let mut sh = Sheet::new(sn);
    sh.header_rows = 1;
    let mut hh: Vec<Cell> = vec!["Posición".into(), "Trabajo (n°)".into(), "Trabajo".into()];
    hh.extend(machines.iter().map(|x| Cell::from(format!("p {x}"))));
    let c_ini = 3 + m;
    hh.push("Montaje".into());
    hh.extend(machines.iter().map(|x| Cell::from(if m == 1 { "C".to_string() } else { format!("C {x}") })));
    let c_s = c_ini;
    let c_c0 = c_ini + 1;
    let c_c = c_c0 + m - 1; // terminación final
    let (c_rr, c_dd, c_ww, c_l, c_t, c_u, c_fl, c_wa) = (c_c + 1, c_c + 2, c_c + 3, c_c + 4, c_c + 5, c_c + 6, c_c + 7, c_c + 8);
    hh.extend(["Disponible", "Entrega", "Peso", "Retraso L", "Tardanza T", "Tardío", "Flujo F", "Espera"].map(Cell::from));
    sh.rows.push(hh);
    for i in 0..n {
        let r = i + 1;
        let start = inicio.get(i).map(|x| (*x + 1) as f64).unwrap_or((i + 1) as f64);
        put(&mut sh, r, 0, Cell::Num((i + 1) as f64));
        put(&mut sh, r, 1, Cell::Input(start));
        let b = rel(r, 1);
        put(&mut sh, r, 2, f(format!("INDEX({dn}!$B$2:$B${},{b})", last + 1)));
        for k in 0..m {
            put(&mut sh, r, 3 + k, f(format!("INDEX({},{b})", dcol(2 + k))));
        }
        put(&mut sh, r, c_rr, f(format!("INDEX({},{b})", dcol(c_r))));
        put(&mut sh, r, c_dd, f(format!("IF(INDEX({},{b})=\"\",\"\",INDEX({},{b}))", dcol(c_d), dcol(c_d))));
        put(&mut sh, r, c_ww, f(format!("INDEX({},{b})", dcol(c_w))));
        // montaje desde el trabajo anterior
        let s_f = if setups.is_some() && i > 0 { format!("INDEX({mont_rango},{},{b})", rel(r - 1, 1)) } else { "0".to_string() };
        put(&mut sh, r, c_s, f(s_f));
        for k in 0..m {
            let pk = rel(r, 3 + k);
            let prev_m = if i > 0 { rel(r - 1, c_c0 + k) } else { "0".into() };
            let prev_k = if k > 0 { rel(r, c_c0 + k - 1) } else { rel(r, c_rr) };
            let fk = if k == 0 {
                format!("MAX({prev_m}+{},{prev_k})+{pk}", rel(r, c_s))
            } else {
                format!("MAX({prev_m},{prev_k})+{pk}")
            };
            put(&mut sh, r, c_c0 + k, f(fk));
        }
        let cc = rel(r, c_c);
        put(&mut sh, r, c_l, f(format!("IF({}=\"\",0,{cc}-{})", rel(r, c_dd), rel(r, c_dd))));
        put(&mut sh, r, c_t, f(format!("MAX(0,{})", rel(r, c_l))));
        put(&mut sh, r, c_u, f(format!("IF({}>0,1,0)", rel(r, c_t))));
        put(&mut sh, r, c_fl, f(format!("{cc}-{}", rel(r, c_rr))));
        let ps = (0..m).map(|k| rel(r, 3 + k)).collect::<Vec<_>>().join("+");
        put(&mut sh, r, c_wa, f(format!("{}-({ps})", rel(r, c_fl))));
    }
    let col = |c: usize| format!("{}:{}", abs(1, c), abs(n, c));
    let ret = if setups.is_some() && cyclic { format!("+INDEX({mont_rango},{},{})", abs(n, 1), abs(1, 1)) } else { String::new() };
    let (etq, form): (&str, String) = match crit.as_str() {
        "cmax" => ("Cmax (makespan)", format!("MAX({})", col(c_c))),
        "tt" => ("ΣT: tardanza total", format!("SUM({})", col(c_t))),
        "twt" => ("ΣwT: tardanza total ponderada", format!("SUMPRODUCT({},{})", col(c_ww), col(c_t))),
        "mt" => ("MT: tardanza media", format!("SUMPRODUCT({},{})/SUM({})", col(c_ww), col(c_t), col(c_ww))),
        "tmax" => ("Tmax: tardanza máxima", format!("MAX({})", col(c_t))),
        "lmax" => ("Lmax: retraso máximo", format!("MAX({})", col(c_l))),
        "ml" => ("ML: retraso medio", format!("SUMPRODUCT({},{})/SUM({})", col(c_ww), col(c_l), col(c_ww))),
        "nt" => ("NT: trabajos tardíos", format!("SUM({})", col(c_u))),
        "tct" => ("ΣC: terminación total", format!("SUM({})", col(c_c))),
        "twc" => ("ΣwC: terminación total ponderada", format!("SUMPRODUCT({},{})", col(c_ww), col(c_c))),
        "mc" => ("MC: terminación media", format!("SUMPRODUCT({},{})/SUM({})", col(c_ww), col(c_c), col(c_ww))),
        "mf" => ("MF: flujo medio", format!("SUMPRODUCT({},{})/SUM({})", col(c_ww), col(c_fl), col(c_ww))),
        "fmax" => ("Fmax: flujo máximo", format!("MAX({})", col(c_fl))),
        "mw" => ("MW: espera media", format!("SUMPRODUCT({},{})/SUM({})", col(c_ww), col(c_wa), col(c_ww))),
        "wmax" => ("Wmax: espera máxima", format!("MAX({})", col(c_wa))),
        "tst" => ("ΣS: tiempo total de montaje", format!("SUM({}){ret}", col(c_s))),
        o => return bad(format!("el criterio {o} no tiene fórmula de Excel en el libro de Solver; usa Cmax, tardanza, terminación, flujo, retraso o montaje")),
    };
    let ro = n + 2;
    put(&mut sh, ro, c_c, etq.into());
    put(&mut sh, ro, c_t, f(form));
    let adj = rango(sn, 1, 1, n, 1);
    let modelo = ModeloSolver {
        objetivo: a1(sn, ro, c_t),
        maximizar: false,
        variables: adj.clone(),
        restricciones: vec![(adj.clone(), 1, n.to_string()), (adj.clone(), 6, "\"AllDifferent\"".into()), (adj.clone(), 4, "\"integer\"".into()), (adj.clone(), 3, "1".into())],
        motor: 3,
        no_negativas: true,
        tiempo: options["excel_time"].as_u64().unwrap_or(100) as u32,
    };
    sh.names = modelo.nombres();
    let mut notas = Sheet::new("Cómo usarlo");
    for l in [
        "Libro hecho por Nativo con el modelo de Solver ya cargado, como en las hojas del curso.",
        "Las celdas amarillas de la hoja «Solver» son el orden (número de trabajo en cada posición).",
        "Para resolver: Datos → Solver → Resolver (motor Evolutionary, orden «AllDifferent», entero entre 1 y n).",
        "El motor Evolutionary es aleatorio: dos corridas pueden dar secuencias distintas y no garantiza el óptimo.",
        "Nativo da el óptimo exacto (ramificación y acotamiento) en el módulo Programación de trabajos.",
    ] {
        notas.rows.push(vec![l.into()]);
    }
    let bytes = xlsx::write(&[sh, datos, notas]);
    Ok(Libro {
        bytes,
        hoja: sn.into(),
        motor: 3,
        celdas: (0..n).map(|i| (i + 1, 1, format!("posición {}", i + 1))).collect(),
        objetivo: (ro, c_t),
        tipo: "secuencia",
        nombres_trabajos: names,
        nota: String::new(),
    })
}

// ------------------------------------------------------------------ programación lineal

/// Libro de un modelo lineal (formato del módulo LP-ILP) con Simplex LP.
pub fn libro_lineal(lp: &Value, valores: &[f64]) -> Result<Libro> {
    let m: iaqsb_lp::model::LpModel = serde_json::from_value(lp.clone()).map_err(|e| ApiError::BadInput(format!("modelo lineal: {e}")))?;
    let nv = m.variables.len();
    if nv == 0 {
        return bad("el modelo no tiene variables");
    }
    let sn = "Modelo";
    let mut sh = Sheet::new(sn);
    sh.header_rows = 1;
    put(&mut sh, 0, 0, "".into());
    for (j, v) in m.variables.iter().enumerate() {
        put(&mut sh, 0, 1 + j, v.name.clone().into());
        put(&mut sh, 1, 1 + j, Cell::Input(valores.get(j).copied().unwrap_or(0.0)));
        put(&mut sh, 2, 1 + j, Cell::Num(v.cost));
    }
    let lastc = nv; // última columna de variables
    put(&mut sh, 1, 0, "Valor".into());
    put(&mut sh, 2, 0, if m.objective == iaqsb_lp::model::Objective::Max { "Maximizar".into() } else { "Minimizar".into() });
    let fila_var = format!("{}:{}", abs(1, 1), abs(1, lastc));
    put(&mut sh, 2, lastc + 1, "Z =".into());
    put(&mut sh, 2, lastc + 2, f(format!("SUMPRODUCT({fila_var},{}:{})", rel(2, 1), rel(2, lastc))));
    // cotas
    put(&mut sh, 3, 0, "Mínimo".into());
    put(&mut sh, 4, 0, "Máximo".into());
    let mut restr: Vec<(String, u8, String)> = vec![];
    let todas_cero = m.variables.iter().all(|v| v.lower.0 == 0.0);
    for (j, v) in m.variables.iter().enumerate() {
        let lo = v.lower.0;
        let up = v.upper.0;
        put(&mut sh, 3, 1 + j, if lo.is_finite() { Cell::Num(lo) } else { "-M".into() });
        put(&mut sh, 4, 1 + j, if up.is_finite() { Cell::Num(up) } else { "M".into() });
        let cell = a1(sn, 1, 1 + j);
        if !todas_cero && lo.is_finite() {
            restr.push((cell.clone(), 3, a1(sn, 3, 1 + j)));
        }
        if up.is_finite() && !matches!(v.var_type, iaqsb_lp::model::VarType::Binary) {
            restr.push((cell.clone(), 1, a1(sn, 4, 1 + j)));
        }
        match v.var_type {
            iaqsb_lp::model::VarType::Integer | iaqsb_lp::model::VarType::SemiInteger => restr.push((cell, 4, "\"integer\"".into())),
            iaqsb_lp::model::VarType::Binary => restr.push((cell, 5, "\"binary\"".into())),
            _ => {}
        }
    }
    // restricciones
    let r0 = 6;
    put(&mut sh, r0, 0, "Restricción".into());
    put(&mut sh, r0, lastc + 1, "Lado izquierdo".into());
    put(&mut sh, r0, lastc + 2, "Sentido".into());
    put(&mut sh, r0, lastc + 3, "Lado derecho".into());
    let idx: std::collections::HashMap<&str, usize> = m.variables.iter().enumerate().map(|(j, v)| (v.name.as_str(), j)).collect();
    for (i, c) in m.constraints.iter().enumerate() {
        let r = r0 + 1 + i;
        let mut coefs = vec![0.0; nv];
        if let Some(t) = &c.terms {
            for (k, a) in t {
                if let Some(&j) = idx.get(k.as_str()) {
                    coefs[j] += a;
                }
            }
        } else {
            for (j, a) in c.coefs.iter().enumerate().take(nv) {
                coefs[j] = *a;
            }
        }
        put(&mut sh, r, 0, c.name.clone().into());
        for j in 0..nv {
            if coefs[j] != 0.0 {
                put(&mut sh, r, 1 + j, Cell::Num(coefs[j]));
            }
        }
        put(&mut sh, r, lastc + 1, f(format!("SUMPRODUCT({fila_var},{}:{})", rel(r, 1), rel(r, lastc))));
        put(&mut sh, r, lastc + 2, c.direction.symbol().into());
        put(&mut sh, r, lastc + 3, Cell::Num(c.rhs));
        let code = match c.direction {
            iaqsb_lp::model::Direction::Le => 1,
            iaqsb_lp::model::Direction::Eq => 2,
            iaqsb_lp::model::Direction::Ge => 3,
        };
        restr.push((a1(sn, r, lastc + 1), code, a1(sn, r, lastc + 3)));
    }
    let modelo = ModeloSolver {
        objetivo: a1(sn, 2, lastc + 2),
        maximizar: m.objective == iaqsb_lp::model::Objective::Max,
        variables: rango(sn, 1, 1, 1, lastc),
        restricciones: restr,
        motor: 2,
        no_negativas: todas_cero,
        tiempo: 100,
    };
    sh.names = modelo.nombres();
    let nota = if nv > 200 { format!("El modelo tiene {nv} variables: el Solver que viene con Excel admite hasta 200.") } else { String::new() };
    let mut notas = Sheet::new("Cómo usarlo");
    for l in [
        "Libro hecho por Nativo con el modelo de Solver ya cargado (motor Simplex LP).",
        "Las celdas amarillas de la fila «Valor» son las variables; la celda Z es el objetivo.",
        "Para resolver: Datos → Solver → Resolver.",
        "Simplex LP da el mismo valor óptimo que Nativo; si hay empates puede escoger otra solución con el mismo valor.",
    ] {
        notas.rows.push(vec![l.into()]);
    }
    if !nota.is_empty() {
        notas.rows.push(vec![nota.clone().into()]);
    }
    Ok(Libro {
        bytes: xlsx::write(&[sh, notas]),
        hoja: sn.into(),
        motor: 2,
        celdas: m.variables.iter().enumerate().map(|(j, v)| (1, 1 + j, v.name.clone())).collect(),
        objetivo: (2, lastc + 2),
        tipo: "valores",
        nombres_trabajos: vec![],
        nota,
    })
}

/// Transporte y asignación en forma de matriz (como se hace en clase).
pub fn libro_transporte(model: &Value, valores: Option<&Vec<Vec<f64>>>) -> Result<Libro> {
    let src = model["sources"].as_array().cloned().unwrap_or_default();
    let dst = model["destinations"].as_array().cloned().unwrap_or_default();
    let (ns, nd) = (src.len(), dst.len());
    if ns == 0 || nd == 0 {
        return bad("hacen falta orígenes y destinos");
    }
    let asig = model["problem_type"] == "assignment";
    let maxi = model["objective"] == "max";
    let sn = "Modelo";
    let mut sh = Sheet::new(sn);
    sh.header_rows = 1;
    // costos
    put(&mut sh, 0, 0, if asig { "Costos (objeto × tarea)" } else { "Costos" }.into());
    for j in 0..nd {
        put(&mut sh, 0, 1 + j, dst[j]["name"].as_str().unwrap_or("").into());
    }
    let mut prohibidas = vec![];
    for i in 0..ns {
        put(&mut sh, 1 + i, 0, src[i]["name"].as_str().unwrap_or("").into());
        for j in 0..nd {
            match model["costs"][i][j].as_f64() {
                Some(c) => put(&mut sh, 1 + i, 1 + j, Cell::Num(c)),
                None => {
                    put(&mut sh, 1 + i, 1 + j, Cell::Num(0.0));
                    prohibidas.push((i, j));
                }
            }
        }
    }
    // variables
    let v0 = ns + 3;
    put(&mut sh, v0 - 1, 0, if asig { "Asignación (1 = sí)" } else { "Unidades enviadas" }.into());
    for j in 0..nd {
        put(&mut sh, v0 - 1, 1 + j, dst[j]["name"].as_str().unwrap_or("").into());
    }
    put(&mut sh, v0 - 1, nd + 1, "Total".into());
    put(&mut sh, v0 - 1, nd + 2, if asig { "Máximo" } else { "Oferta" }.into());
    let mut restr = vec![];
    let sup: Vec<f64> = src.iter().map(|s| if asig { 1.0 } else { s["supply"].as_f64().unwrap_or(0.0) }).collect();
    let dem: Vec<f64> = dst.iter().map(|d| if asig { 1.0 } else { d["demand"].as_f64().unwrap_or(0.0) }).collect();
    let (ts, td): (f64, f64) = (sup.iter().sum(), dem.iter().sum());
    for i in 0..ns {
        let r = v0 + i;
        put(&mut sh, r, 0, src[i]["name"].as_str().unwrap_or("").into());
        for j in 0..nd {
            put(&mut sh, r, 1 + j, Cell::Input(valores.and_then(|v| v.get(i)).and_then(|x| x.get(j)).copied().unwrap_or(0.0)));
        }
        put(&mut sh, r, nd + 1, f(format!("SUM({}:{})", rel(r, 1), rel(r, nd))));
        put(&mut sh, r, nd + 2, Cell::Num(sup[i]));
        restr.push((a1(sn, r, nd + 1), if ts <= td + 1e-9 { 2 } else { 1 }, a1(sn, r, nd + 2)));
    }
    let rt = v0 + ns;
    put(&mut sh, rt, 0, "Total".into());
    put(&mut sh, rt + 1, 0, if asig { "Máximo" } else { "Demanda" }.into());
    for j in 0..nd {
        put(&mut sh, rt, 1 + j, f(format!("SUM({}:{})", rel(v0, 1 + j), rel(v0 + ns - 1, 1 + j))));
        put(&mut sh, rt + 1, 1 + j, Cell::Num(dem[j]));
        restr.push((a1(sn, rt, 1 + j), if td <= ts + 1e-9 { 2 } else { 1 }, a1(sn, rt + 1, 1 + j)));
    }
    for (i, j) in &prohibidas {
        restr.push((a1(sn, v0 + i, 1 + j), 2, "0".into()));
    }
    let ro = rt + 3;
    put(&mut sh, ro, 0, if maxi { "Beneficio total" } else { "Costo total" }.into());
    put(&mut sh, ro, 1, f(format!("SUMPRODUCT({}:{},{}:{})", rel(1, 1), rel(ns, nd), rel(v0, 1), rel(v0 + ns - 1, nd))));
    let modelo = ModeloSolver {
        objetivo: a1(sn, ro, 1),
        maximizar: maxi,
        variables: rango(sn, v0, 1, v0 + ns - 1, nd),
        restricciones: restr,
        motor: 2,
        no_negativas: true,
        tiempo: 100,
    };
    sh.names = modelo.nombres();
    let mut notas = Sheet::new("Cómo usarlo");
    for l in [
        "Libro hecho por Nativo con el modelo de Solver ya cargado (motor Simplex LP).",
        "Las celdas amarillas son las variables (unidades o asignación); la celda del total es el objetivo.",
        "Para resolver: Datos → Solver → Resolver.",
        "Simplex LP da el mismo valor óptimo que Nativo; si hay empates puede escoger otra solución con el mismo valor.",
    ] {
        notas.rows.push(vec![l.into()]);
    }
    let mut celdas = vec![];
    for i in 0..ns {
        for j in 0..nd {
            celdas.push((v0 + i, 1 + j, format!("{} → {}", src[i]["name"].as_str().unwrap_or(""), dst[j]["name"].as_str().unwrap_or(""))));
        }
    }
    Ok(Libro { bytes: xlsx::write(&[sh, notas]), hoja: sn.into(), motor: 2, celdas, objetivo: (ro, 1), tipo: "valores", nombres_trabajos: vec![], nota: String::new() })
}

// ------------------------------------------------------------------ armar y correr

fn nombre_archivo(model: &Value) -> String {
    let n: String = model["name"].as_str().unwrap_or("modelo").chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
    format!("{} (Solver).xlsx", n.trim())
}

/// El libro de Excel con Solver para un modelo de un módulo; `desde_nativo`: las
/// celdas de decisión empiezan con la solución de Nativo (si no, con 1, 2, …, n o ceros).
pub fn libro(module: &str, model: &Value, options: &Value, desde_nativo: bool) -> Result<Libro> {
    let mut opts = options.clone();
    if !opts.is_object() {
        opts = json!({});
    }
    match module {
        "job" => {
            let inicio: Vec<usize> = if desde_nativo {
                let r = crate::solve(module, model.clone(), Some(opts.clone()))?;
                let names: Vec<String> = model["jobs"].as_array().map(|a| a.iter().map(|j| j["name"].as_str().unwrap_or("").to_string()).collect()).unwrap_or_default();
                r["data"]["sequence"].as_array().map(|s| s.iter().filter_map(|x| names.iter().position(|n| Some(n.as_str()) == x.as_str())).collect()).unwrap_or_default()
            } else {
                vec![]
            };
            libro_secuencia(model, &opts, &inicio)
        }
        "lp" => {
            let lpm = if model.get("variables").is_some() { model.clone() } else { crate::call("convert", json!({"model": model, "to": "json"}))?["model"].clone() };
            let valores: Vec<f64> = if desde_nativo {
                let r = crate::solve("lp", lpm.clone(), Some(opts))?;
                r["variables"].as_array().map(|a| a.iter().map(|v| v["value"].as_f64().unwrap_or(0.0)).collect()).unwrap_or_default()
            } else {
                vec![]
            };
            libro_lineal(&lpm, &valores)
        }
        "net" if matches!(model["problem_type"].as_str(), Some("transportation") | Some("assignment")) => {
            let vals = if desde_nativo {
                let r = crate::solve("net", model.clone(), Some(opts))?;
                let src: Vec<&str> = model["sources"].as_array().map(|a| a.iter().map(|x| x["name"].as_str().unwrap_or("")).collect()).unwrap_or_default();
                let dst: Vec<&str> = model["destinations"].as_array().map(|a| a.iter().map(|x| x["name"].as_str().unwrap_or("")).collect()).unwrap_or_default();
                let mut v = vec![vec![0.0; dst.len()]; src.len()];
                for fl in r["data"]["shipments"].as_array().into_iter().flatten() {
                    let (a, b) = (fl["from"].as_str().unwrap_or(""), fl["to"].as_str().unwrap_or(""));
                    if let (Some(i), Some(j)) = (src.iter().position(|x| *x == a), dst.iter().position(|x| *x == b)) {
                        v[i][j] = fl["quantity"].as_f64().unwrap_or(0.0);
                    }
                }
                for pa in r["data"]["assignments"].as_array().into_iter().flatten() {
                    if let (Some(i), Some(j)) = (src.iter().position(|x| Some(*x) == pa["object"].as_str()), dst.iter().position(|x| Some(*x) == pa["task"].as_str())) {
                        v[i][j] = 1.0;
                    }
                }
                Some(v)
            } else {
                None
            };
            libro_transporte(model, vals.as_ref())
        }
        _ => {
            // cualquier módulo cuyo informe trae el modelo lineal equivalente
            let r = crate::solve(module, model.clone(), Some(opts))?;
            match r["data"].get("lp_model").filter(|x| !x.is_null()) {
                Some(lpm) => libro_lineal(lpm, &[]),
                None => bad(format!("el módulo {module} (o este tipo de problema) todavía no tiene libro con el Solver de Excel")),
            }
        }
    }
}

/// Operación `excel_solver_book`: el libro para descargar.
pub fn op_libro(module: &str, model: Value, options: Value) -> Result<Value> {
    let l = libro(module, &model, &options, true)?;
    Ok(json!({"base64": iaqsb_render::base64(&l.bytes), "filename": nombre_archivo(&model), "engine": motor_nombre(l.motor), "note": l.nota}))
}

fn motor_nombre(m: u8) -> &'static str {
    match m {
        1 => "GRG Nonlinear",
        2 => "Simplex LP",
        _ => "Evolutionary",
    }
}

/// Mensaje de Solver según el código que devuelve SolverSolve.
pub fn mensaje_solver(c: i64) -> &'static str {
    match c {
        0 => "Solver encontró una solución que cumple todas las restricciones y las condiciones de optimalidad.",
        1 => "Solver convergió en la solución actual; se cumplen todas las restricciones.",
        2 => "Solver no puede mejorar la solución actual; se cumplen todas las restricciones.",
        3 => "Se detuvo al llegar al máximo de iteraciones.",
        4 => "Los valores de la celda objetivo no convergen.",
        5 => "Solver no encontró una solución factible.",
        6 => "Solver se detuvo a pedido del usuario.",
        7 => "No se cumplen las condiciones de linealidad que necesita Simplex LP.",
        8 => "El problema es demasiado grande para Solver.",
        9 => "Solver encontró un valor de error en una celda objetivo o de restricción.",
        10 => "Se detuvo al llegar al tiempo máximo.",
        11 => "No hay memoria suficiente.",
        13 => "Error en el modelo: revisa las celdas y las restricciones.",
        14 => "Solver encontró una solución entera dentro de la tolerancia; se cumplen todas las restricciones.",
        15 => "Se detuvo al llegar al máximo de soluciones factibles.",
        16 => "Se detuvo al llegar al máximo de subproblemas.",
        17 => "Solver convergió en probabilidad a una solución global.",
        18 => "Todas las variables deben tener cotas inferior y superior.",
        19 => "Las cotas de las variables chocan con una restricción binaria o «AllDifferent».",
        20 => "Las cotas de las variables no permiten una solución factible.",
        _ => "Solver terminó con un código desconocido.",
    }
}

const GUION: &str = r#"param([string]$Libro, [string]$Hoja)
$ErrorActionPreference = "Stop"
$xl = New-Object -ComObject Excel.Application
try {
    $xl.Visible = $false
    $xl.DisplayAlerts = $false
    $xl.ScreenUpdating = $false
    $solver = Join-Path $xl.LibraryPath "SOLVER\SOLVER.XLAM"
    if (-not (Test-Path $solver)) { throw "NO_SOLVER" }
    $null = $xl.Workbooks.Open($solver)
    $wb = $xl.Workbooks.Open($Libro)
    $ws = $wb.Worksheets.Item($Hoja)
    $null = $ws.Activate()
    try { $xl.Run("SOLVER.XLAM!Auto_open") } catch { }
    $t0 = Get-Date
    $r = $xl.Run("Solver.xlam!SolverSolve", $true)
    $seg = ((Get-Date) - $t0).TotalSeconds
    $null = $xl.Run("Solver.xlam!SolverFinish", 1)
    $wb.Save()
    $wb.Close($false)
    Write-Output ("RESULTADO {0} {1}" -f $r, $seg.ToString([System.Globalization.CultureInfo]::InvariantCulture))
}
finally {
    $xl.Quit()
    [System.Runtime.InteropServices.Marshal]::ReleaseComObject($xl) | Out-Null
}
"#;

/// Corre el Solver de Excel sobre el libro (Windows con Excel). Devuelve el libro
/// resuelto, el código de Solver y los segundos.
pub fn correr_excel(bytes: &[u8], hoja: &str) -> Result<(Vec<u8>, i64, f64)> {
    if !cfg!(windows) {
        return bad("el Solver de Excel se puede usar desde Nativo solo en Windows con Excel instalado; en otro sistema descarga el libro y resuélvelo en Excel");
    }
    let dir = std::env::temp_dir().join(format!("nativo-solver-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
    std::fs::create_dir_all(&dir).map_err(|e| ApiError::BadInput(e.to_string()))?;
    let libro = dir.join("modelo.xlsx");
    let guion = dir.join("solver.ps1");
    std::fs::write(&libro, bytes).map_err(|e| ApiError::BadInput(e.to_string()))?;
    // con BOM para que PowerShell 5 lea bien las tildes
    let mut g = vec![0xEF, 0xBB, 0xBF];
    g.extend_from_slice(GUION.as_bytes());
    std::fs::write(&guion, g).map_err(|e| ApiError::BadInput(e.to_string()))?;
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]).arg(&guion).arg("-Libro").arg(&libro).arg("-Hoja").arg(hoja);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // sin ventana de consola
    }
    let out = cmd.output().map_err(|e| ApiError::BadInput(format!("no se pudo abrir PowerShell: {e}")))?;
    let txt = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    let res = txt.lines().find_map(|l| l.trim().strip_prefix("RESULTADO ").map(|x| x.to_string()));
    let r = match res {
        Some(x) => {
            let mut it = x.split_whitespace();
            let c: i64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(-1);
            let s: f64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            let b = std::fs::read(&libro).map_err(|e| ApiError::BadInput(e.to_string()))?;
            Ok((b, c, s))
        }
        None if txt.contains("NO_SOLVER") => bad("Excel no tiene el complemento Solver (Archivo → Opciones → Complementos → Solver)"),
        None if txt.contains("80040154") || txt.contains("Excel.Application") => bad("no se encontró Microsoft Excel en este equipo"),
        None => bad(format!("Excel no pudo resolver el libro: {}", txt.lines().filter(|l| !l.trim().is_empty()).take(4).collect::<Vec<_>>().join(" "))),
    };
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// Operación `excel_solver_run`: arma el libro, lo resuelve con el Solver de Excel y
/// compara con Nativo. En la secuenciación, Excel parte del orden 1, 2, …, n (como
/// en clase) y el informe es el de la secuencia que encontró Excel.
pub fn op_correr(module: &str, model: Value, options: Value) -> Result<Value> {
    let mut opts = if options.is_object() { options } else { json!({}) };
    let l = libro(module, &model, &opts, false)?;
    let (bytes, codigo, seg) = correr_excel(&l.bytes, &l.hoja)?;
    let hojas = xlsx::read(&bytes).map_err(ApiError::BadInput)?;
    let sh = hojas.iter().find(|s| s.name == l.hoja).ok_or_else(|| ApiError::BadInput("el libro resuelto no tiene la hoja del modelo".into()))?;
    let obj = sh.cell(l.objetivo.0, l.objetivo.1).num();
    // Nativo, con su método exacto, para comparar
    let mut exacto = opts.clone();
    if module == "job" {
        exacto["machine_method"] = json!("optimal");
        exacto["flow_method"] = json!("enumeration");
    }
    let nativo = crate::solve(module, model.clone(), Some(exacto))?;
    let mut out = json!({
        "engine": motor_nombre(l.motor),
        "code": codigo,
        "message": mensaje_solver(codigo),
        "seconds": (seg * 100.0).round() / 100.0,
        "excel_objective": obj,
        "note": l.nota,
    });
    if l.tipo == "secuencia" {
        let seq: Vec<String> = l.celdas.iter().filter_map(|c| sh.cell(c.0, c.1).num()).map(|x| l.nombres_trabajos.get((x.round() as usize).saturating_sub(1)).cloned().unwrap_or_default()).collect();
        opts["sequence"] = json!(seq.join(", "));
        let rep = crate::solve(module, model, Some(opts))?;
        out["sequence"] = json!(seq);
        out["report"] = rep;
        out["nativo_sequence"] = nativo["data"]["sequence"].clone();
        out["nativo_headline"] = nativo["headline"].clone();
        out["nativo_optimal"] = nativo["data"]["optimal"].clone();
    } else {
        let vals: Vec<Value> = l.celdas.iter().map(|c| json!({"name": c.2, "value": sh.cell(c.0, c.1).num().unwrap_or(0.0)})).filter(|v| v["value"].as_f64().map(|x| x.abs() > 1e-9).unwrap_or(false)).collect();
        out["values"] = json!(vals);
        out["nativo_headline"] = nativo["headline"].clone();
        out["nativo_objective"] = nativo.get("objective_value").cloned().or_else(|| nativo["data"].get("objective_value").cloned()).unwrap_or(Value::Null);
    }
    Ok(out)
}
