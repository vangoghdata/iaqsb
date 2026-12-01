//! TOC · Teoría de restricciones y kanban (no existe en WinQSB).
//!
//! - Mezcla de productos con un cuello de botella: throughput (T = precio −
//!   costo totalmente variable), carga de los recursos, T por minuto del cuello
//!   de botella, la mezcla de TOC frente a la tradicional (por margen) y la
//!   óptima (programación entera con HiGHS), utilidad neta, ROI, productividad
//!   y rotación, con los cinco pasos de Goldratt.
//! - Kanban: número de contenedores N = D·L·(1 + α) / C, redondeado hacia arriba.

use iaqsb_core::solver::{self, Kind as VarKind, Model as MipModel, Params};
use iaqsb_core::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum TocType {
    #[default]
    Mezcla,
    Kanban,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, Default)]
pub struct Product {
    pub name: String,
    #[serde(default)]
    pub price: f64,
    /// Costo totalmente variable por unidad (materia prima).
    #[serde(default)]
    pub raw_material: f64,
    /// Mano de obra por unidad (en TOC es gasto de operación).
    #[serde(default)]
    pub labor: f64,
    /// Costos generales de fabricación por unidad (en TOC es gasto de operación).
    #[serde(default)]
    pub overhead: f64,
    /// Demanda del período (vacío = sin límite).
    #[serde(default)]
    pub demand: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, Default)]
pub struct Resource {
    pub name: String,
    /// Tiempo disponible en el período (vacío = sin límite).
    #[serde(default)]
    pub capacity: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, Default)]
pub struct KanbanItem {
    pub name: String,
    /// Demanda por unidad de tiempo.
    #[serde(default)]
    pub demand: f64,
    /// Tiempo de reposición (espera más proceso más transporte).
    #[serde(default)]
    pub lead_time: f64,
    /// Stock de seguridad como fracción (0.1) o porcentaje (10) de lo requerido.
    #[serde(default)]
    pub safety: f64,
    /// Unidades por contenedor.
    #[serde(default)]
    pub container: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TocModel {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub problem_type: TocType,
    #[serde(default = "minute")]
    pub time_unit: String,
    #[serde(default)]
    pub products: Vec<Product>,
    #[serde(default)]
    pub resources: Vec<Resource>,
    /// Minutos (u otra unidad) de cada producto en cada recurso: producto × recurso.
    #[serde(default)]
    pub times: Vec<Vec<Option<f64>>>,
    /// Gasto de operación del período (mano de obra, costos generales…).
    #[serde(default)]
    pub operating_expense: Option<f64>,
    /// Inversión o inventario (I), para el ROI y la rotación.
    #[serde(default)]
    pub inventory: Option<f64>,
    #[serde(default)]
    pub items: Vec<KanbanItem>,
}

fn minute() -> String {
    "minuto".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct TocOptions {
    pub steps: bool,
    /// Unidades enteras en la mezcla óptima.
    pub integer: bool,
}

impl Default for TocOptions {
    fn default() -> Self {
        TocOptions { steps: true, integer: true }
    }
}

pub struct Toc;

impl TypedModule for Toc {
    type Model = TocModel;
    type Options = TocOptions;

    fn file_tag(&self) -> &'static str {
        "IAQSB-TOC"
    }

    fn spec(&self) -> ModuleSpec {
        let mut prod = Axis::new("products", "Producto").add("Añadir producto");
        for f in [
            Field::number("price", "Precio de venta"),
            Field::number("raw_material", "Materia prima (costo totalmente variable)"),
            Field::number("labor", "Mano de obra").help("En TOC es gasto de operación; solo se usa para el margen tradicional"),
            Field::number("overhead", "Costos generales").help("En TOC es gasto de operación; solo se usa para el margen tradicional"),
            Field::number("demand", "Demanda del período").optional(),
        ] {
            prod = prod.extra(f);
        }
        let res = Axis::new("resources", "Recurso").add("Añadir recurso").extra(Field::number("capacity", "Tiempo disponible").optional().help("Vacío = sin límite"));
        ModuleSpec {
            id: "toc".into(),
            winqsb: "Nuevo".into(),
            name: "Teoría de restricciones y kanban".into(),
            description: "Throughput, cuello de botella, mezcla de TOC frente a la tradicional y la óptima, utilidad neta y ROI; número de kanbans".into(),
            file_ext: "TOC".into(),
            problem_types: vec![
                ProblemType {
                    id: "mezcla".into(),
                    label: "Throughput y mezcla de productos".into(),
                    description: "Productos que pasan por recursos con tiempo limitado: cuál es el cuello de botella y qué conviene producir".into(),
                    dims: vec![Field::integer("products", "Número de productos", 2), Field::integer("resources", "Número de recursos", 3)],
                    layout: vec![
                        Widget::params(None, vec![Field::text("time_unit", "Unidad de tiempo"), Field::number("operating_expense", "Gasto de operación del período").optional(), Field::number("inventory", "Inversión (inventario)").optional()]),
                        Widget::matrix(Some("Tiempo de cada producto en cada recurso"), "times", prod, res, Field::number("t", "Tiempo").optional().help("Una celda vacía significa que el producto no pasa por ese recurso.")),
                    ],
                },
                ProblemType {
                    id: "kanban".into(),
                    label: "Número de kanbans".into(),
                    description: "Contenedores kanban: N = D·L·(1 + α) / C".into(),
                    dims: vec![Field::integer("items", "Número de artículos", 1)],
                    layout: vec![
                        Widget::params(None, vec![Field::text("time_unit", "Unidad de tiempo")]),
                        Widget::records(
                            Some("Artículos"),
                            "items",
                            vec![
                                Field::text("name", "Artículo"),
                                Field::number("demand", "Demanda por unidad de tiempo (D)"),
                                Field::number("lead_time", "Tiempo de reposición (L)"),
                                Field::number("safety", "Stock de seguridad (α)").help("Fracción (0.1) o porcentaje (10) de lo requerido"),
                                Field::number("container", "Unidades por contenedor (C)"),
                            ],
                            Some("Añadir artículo"),
                        ),
                    ],
                },
            ],
            options: vec![Field::boolean("steps", "Mostrar paso a paso", true), Field::boolean("integer", "Unidades enteras en la mezcla óptima", true).show_if("problem_type", &["mezcla"])],
        }
    }

    fn template(&self, pt: &str, dims: &Value) -> Result<TocModel, ModError> {
        let t: TocType = serde_json::from_value(Value::from(pt)).map_err(|_| ModError::Invalid(format!("tipo de problema desconocido: {pt}")))?;
        let mut m = TocModel { name: "Teoría de restricciones".into(), problem_type: t, time_unit: "minuto".into(), products: vec![], resources: vec![], times: vec![], operating_expense: None, inventory: None, items: vec![] };
        match t {
            TocType::Mezcla => {
                let n = dim(dims, "products", 2, 1, 1000)?;
                let k = dim(dims, "resources", 3, 1, 200)?;
                m.products = (1..=n).map(|i| Product { name: format!("P{i}"), ..Default::default() }).collect();
                m.resources = (1..=k).map(|i| Resource { name: format!("R{i}"), capacity: None }).collect();
                m.times = vec![vec![None; k]; n];
            }
            TocType::Kanban => {
                let n = dim(dims, "items", 1, 1, 1000)?;
                m.name = "Kanban".into();
                m.items = (1..=n).map(|i| KanbanItem { name: format!("Artículo {i}"), ..Default::default() }).collect();
            }
        }
        Ok(m)
    }

    fn solve(&self, m: &TocModel, o: &TocOptions) -> Result<Report, ModError> {
        match m.problem_type {
            TocType::Mezcla => solve_mix(m, o),
            TocType::Kanban => solve_kanban(m, o),
        }
    }

    fn read(&self, bytes: &[u8]) -> Result<TocModel, ModError> {
        let s = String::from_utf8_lossy(bytes);
        let s = s.trim_start_matches('\u{feff}');
        let (head, rest) = s.split_once('\n').unwrap_or((s, ""));
        if !head.trim().to_ascii_uppercase().starts_with("IAQSB-TOC") {
            return Err(ModError::Format("no es un archivo de teoría de restricciones de IAQSB".into()));
        }
        serde_json::from_str(rest).map_err(|e| ModError::Format(e.to_string()))
    }

    fn write(&self, m: &TocModel) -> Result<Vec<u8>, ModError> {
        Ok(format!("IAQSB-TOC\n{}", serde_json::to_string_pretty(m).unwrap()).into_bytes())
    }

    fn examples(&self) -> Vec<(&'static str, TocModel)> {
        let ex = |s: &str| serde_json::from_str::<TocModel>(s).unwrap();
        vec![("p_y_q", ex(include_str!("ejemplos/p_y_q.json"))), ("kanban_clase", ex(include_str!("ejemplos/kanban.json")))]
    }
}

/// Plan de producción y su resultado.
struct Plan {
    q: Vec<f64>,
    t: f64,
}

fn fill(order: &[usize], time: &dyn Fn(usize, usize) -> f64, cap: &[Option<f64>], demand: &[Option<f64>], integer: bool) -> Vec<f64> {
    let n = demand.len();
    let k = cap.len();
    let mut rem: Vec<f64> = cap.iter().map(|c| c.unwrap_or(f64::INFINITY)).collect();
    let mut q = vec![0.0; n];
    for &i in order {
        let mut x = demand[i].unwrap_or(f64::INFINITY);
        for r in 0..k {
            let t = time(i, r);
            if t > 0.0 {
                x = x.min(rem[r] / t);
            }
        }
        if !x.is_finite() {
            x = 0.0;
        }
        if integer {
            x = (x + 1e-9).floor();
        }
        x = x.max(0.0);
        for r in 0..k {
            rem[r] -= x * time(i, r);
        }
        q[i] = x;
    }
    q
}

fn solve_mix(m: &TocModel, o: &TocOptions) -> Result<Report, ModError> {
    let n = m.products.len();
    let k = m.resources.len();
    if n == 0 {
        return invalid("hace falta al menos un producto");
    }
    check_names("productos", &m.products.iter().map(|x| &x.name).collect::<Vec<_>>())?;
    check_names("recursos", &m.resources.iter().map(|x| &x.name).collect::<Vec<_>>())?;
    let u = &m.time_unit;
    let time = |i: usize, r: usize| m.times.get(i).and_then(|v| v.get(r)).copied().flatten().unwrap_or(0.0).max(0.0);
    let tp: Vec<f64> = m.products.iter().map(|p| p.price - p.raw_material).collect();
    let trad: Vec<f64> = m.products.iter().map(|p| p.price - p.raw_material - p.labor - p.overhead).collect();
    let cap: Vec<Option<f64>> = m.resources.iter().map(|r| r.capacity).collect();
    let demand: Vec<Option<f64>> = m.products.iter().map(|p| p.demand).collect();
    // carga de cada recurso con toda la demanda
    let load: Vec<Option<f64>> = (0..k).map(|r| if demand.iter().all(|d| d.is_some()) { Some((0..n).map(|i| demand[i].unwrap() * time(i, r)).sum()) } else { None }).collect();
    let util: Vec<Option<f64>> = (0..k).map(|r| match (load[r], cap[r]) {
        (Some(l), Some(c)) if c > 0.0 => Some(l / c),
        _ => None,
    }).collect();
    // cuello de botella: mayor utilización; sin capacidades, el de más tiempo
    let bott: Option<usize> = if k == 0 {
        None
    } else if util.iter().any(|x| x.is_some()) {
        (0..k).filter(|&r| util[r].is_some()).max_by(|&a, &b| util[a].unwrap().partial_cmp(&util[b].unwrap()).unwrap())
    } else {
        (0..k).max_by(|&a, &b| (0..n).map(|i| time(i, a)).sum::<f64>().partial_cmp(&(0..n).map(|i| time(i, b)).sum::<f64>()).unwrap())
    };
    let constrained = bott.map(|b| util[b].map(|x| x > 1.0 + 1e-9).unwrap_or(false)).unwrap_or(false);
    let t_per = |i: usize| bott.map(|b| time(i, b)).filter(|t| *t > 0.0).map(|t| tp[i] / t);

    let mut prod = Table::new(Some("Productos"), &["Producto", "Precio", "Materia prima", "Throughput T", "Mano de obra", "Costos generales", "Margen tradicional", &format!("Tiempo en el cuello ({u})"), &format!("T por {u} del cuello")]).left(0);
    for i in 0..n {
        let p = &m.products[i];
        prod.row(cells![&p.name, tidy(p.price), tidy(p.raw_material), tidy(tp[i]), tidy(p.labor), tidy(p.overhead), tidy(trad[i]), bott.map(|b| tidy(time(i, b))), t_per(i).map(tidy)]);
    }
    let mut rt = Table::new(Some("Recursos"), &["Recurso", &format!("Disponible ({u})"), "Carga con toda la demanda", "Utilización (%)"]).left(0);
    for r in 0..k {
        rt.row_tone(cells![&m.resources[r].name, cap[r].map(tidy), load[r].map(tidy), util[r].map(|x| tidy(100.0 * x))], if Some(r) == bott { Tone::Highlight } else { Tone::Normal });
    }

    let oe = m.operating_expense;
    let mut sol = vec![];
    let mut st = vec![];
    let mut data = json!({"throughput": tp, "traditional_margin": trad, "bottleneck": bott.map(|b| m.resources[b].name.clone()), "load": load, "utilization": util});
    let headline;
    let has_mix = demand.iter().all(|d| d.is_some()) && cap.iter().any(|c| c.is_some());
    if has_mix {
        let b = bott.unwrap();
        // plan de TOC: por T por minuto del cuello de botella
        let mut by_toc: Vec<usize> = (0..n).collect();
        by_toc.sort_by(|&a, &c| t_per(c).unwrap_or(f64::INFINITY).partial_cmp(&t_per(a).unwrap_or(f64::INFINITY)).unwrap().then(a.cmp(&c)));
        let mut by_trad: Vec<usize> = (0..n).collect();
        by_trad.sort_by(|&a, &c| trad[c].partial_cmp(&trad[a]).unwrap().then(a.cmp(&c)));
        let plan = |q: Vec<f64>| Plan { t: (0..n).map(|i| q[i] * tp[i]).sum(), q };
        let toc = plan(fill(&by_toc, &time, &cap, &demand, o.integer));
        let tra = plan(fill(&by_trad, &time, &cap, &demand, o.integer));
        // óptima
        let mut mm = MipModel { name: "mezcla".into(), maximize: true, ..Default::default() };
        let x: Vec<usize> = (0..n).map(|i| mm.add_col(format!("q_{i}"), tp[i], 0.0, demand[i].unwrap(), if o.integer { VarKind::Integer } else { VarKind::Continuous })).collect();
        let mut rows = vec![];
        for r in 0..k {
            if let Some(c) = cap[r] {
                rows.push((r, mm.add_row(format!("cap_{r}"), (0..n).map(|i| (x[i], time(i, r))).filter(|a| a.1 != 0.0).collect(), f64::NEG_INFINITY, c)));
            }
        }
        let s = solver::solve(&mm, &Params::default());
        if !s.has_solution {
            return invalid(format!("no se encontró la mezcla óptima ({})", s.message));
        }
        let opt = plan((0..n).map(|i| tidy(s.x[i])).collect());
        // valor de una unidad de tiempo más en el cuello (relajación lineal)
        let mut lp = mm.clone();
        lp.cols.iter_mut().for_each(|c| c.kind = VarKind::Continuous);
        let ls = solver::solve(&lp, &Params::default());
        let shadow = ls.row_dual.as_ref().and_then(|d| rows.iter().find(|x| x.0 == b).map(|x| d[x.1].abs()));
        let net = |t: f64| oe.map(|g| t - g);
        let mut pt = Table::new(Some("Mezcla de productos"), &["Producto", "Demanda", "Plan de TOC", "Plan tradicional (por margen)", "Plan óptimo"]).left(0);
        for i in 0..n {
            pt.row(cells![&m.products[i].name, demand[i].map(tidy), tidy(toc.q[i]), tidy(tra.q[i]), tidy(opt.q[i])]);
        }
        pt.row_tone(cells!["Throughput total", None::<f64>, tidy(toc.t), tidy(tra.t), tidy(opt.t)], Tone::Highlight);
        if let Some(g) = oe {
            pt.row(cells!["Gasto de operación", None::<f64>, tidy(g), tidy(g), tidy(g)]);
            pt.row_tone(cells!["Utilidad neta (T − GO)", None::<f64>, tidy(toc.t - g), tidy(tra.t - g), tidy(opt.t - g)], Tone::Highlight);
        }
        let mut used = Table::new(Some("Uso de los recursos con la mezcla óptima"), &["Recurso", "Disponible", "Usado", "Sobrante"]).left(0);
        for r in 0..k {
            let us: f64 = (0..n).map(|i| opt.q[i] * time(i, r)).sum();
            used.row(cells![&m.resources[r].name, cap[r].map(tidy), tidy(us), cap[r].map(|c| tidy(c - us))]);
        }
        let mut meas = vec![metric_main("Throughput", tidy(opt.t))];
        if let Some(g) = oe {
            meas.push(metric("Utilidad neta", tidy(opt.t - g)));
            meas.push(metric("Productividad T / GO", tidy(opt.t / g.max(1e-12))));
            if let Some(i) = m.inventory {
                meas.push(metric("ROI (T − GO) / I (%)", tidy(100.0 * (opt.t - g) / i.max(1e-12))));
                meas.push(metric("Rotación T / I", tidy(opt.t / i.max(1e-12))));
            }
        }
        meas.push(metric("Cuello de botella", m.resources[b].name.as_str()));
        sol.push(metrics(meas));
        sol.push(pt.clone().block());
        sol.push(prod.clone().block());
        sol.push(rt.clone().block());
        sol.push(used.block());
        headline = match oe {
            Some(g) => format!(
                "Cuello de botella: {}. Mezcla óptima con throughput {} y utilidad neta {} (plan de TOC: {}; plan por margen: {}).",
                m.resources[b].name,
                fmt(tidy(opt.t)),
                fmt(tidy(opt.t - g)),
                fmt(tidy(toc.t - g)),
                fmt(tidy(tra.t - g))
            ),
            None => format!("Cuello de botella: {}. Mezcla óptima con throughput {} (plan de TOC: {}; plan por margen: {}).", m.resources[b].name, fmt(tidy(opt.t)), fmt(tidy(toc.t)), fmt(tidy(tra.t))),
        };
        if o.steps {
            let rank = by_toc.iter().map(|&i| format!("{} ({})", m.products[i].name, t_per(i).map(|x| fmt(tidy(x))).unwrap_or("–".into()))).collect::<Vec<_>>().join(", ");
            st = vec![
                step("1. Identificar la restricción", format!("Con toda la demanda, el recurso más cargado es {} ({} % de su tiempo disponible){}.", m.resources[b].name, fmt(tidy(100.0 * util[b].unwrap_or(0.0))), if constrained { ": no alcanza para todo, es el cuello de botella" } else { "; ninguno pasa del 100 %, el mercado es la restricción" }), vec![rt.block()]),
                step(
                    "2. Explotar la restricción",
                    format!("Cada producto deja un throughput T = precio − materia prima; la mano de obra y los costos generales son gasto de operación, no cambian con la mezcla. En el cuello se prioriza el que más T deja por {u} de cuello: {rank}."),
                    vec![prod.block()],
                ),
                step("3. Subordinar todo lo demás", "Se produce en ese orden hasta agotar el tiempo del cuello de botella (sin pasarse en los demás recursos). Los otros recursos trabajan al ritmo del cuello: producir más en ellos solo crea inventario.", vec![pt.block()]),
                step(
                    "4. Elevar la restricción",
                    match shadow {
                        Some(sv) if sv > 1e-9 => format!("Una {u} más en {} vale {} de throughput (precio sombra de la relajación lineal): es lo máximo que conviene pagar por ampliarlo.", m.resources[b].name, fmt(tidy(sv))),
                        _ => format!("Con esta demanda, más tiempo en {} no aumenta el throughput.", m.resources[b].name),
                    },
                    vec![],
                ),
                step("5. Volver al paso 1", "Si al elevarla la restricción se rompe, el cuello de botella pasa a otro recurso (o al mercado): hay que repetir el análisis sin dejar que la inercia se vuelva la restricción.", vec![]),
            ];
        }
        data["toc_plan"] = json!(toc.q);
        data["traditional_plan"] = json!(tra.q);
        data["optimal_plan"] = json!(opt.q);
        data["throughput_total"] = json!({"toc": tidy(toc.t), "traditional": tidy(tra.t), "optimal": tidy(opt.t)});
        data["net_profit"] = json!({"toc": net(toc.t).map(tidy), "traditional": net(tra.t).map(tidy), "optimal": net(opt.t).map(tidy)});
        data["shadow_price"] = json!(shadow.map(tidy));
    } else {
        // throughput por unidad (sin mezcla)
        let mut meas = vec![];
        if n == 1 {
            meas.push(metric_main("Throughput T por unidad", tidy(tp[0])));
            if let Some(v) = t_per(0) {
                meas.push(metric(format!("T por {u} del cuello"), tidy(v)));
            }
            meas.push(metric("Margen tradicional", tidy(trad[0])));
            headline = match t_per(0) {
                Some(v) => format!("Throughput de {}: T = {} − {} = {} por unidad; {} por {u} del cuello de botella.", m.products[0].name, fmt(tidy(m.products[0].price)), fmt(tidy(m.products[0].raw_material)), fmt(tidy(tp[0])), fmt(tidy(v))),
                None => format!("Throughput de {}: T = {} − {} = {} por unidad.", m.products[0].name, fmt(tidy(m.products[0].price)), fmt(tidy(m.products[0].raw_material)), fmt(tidy(tp[0]))),
            };
        } else {
            let best = (0..n).max_by(|&a, &b| t_per(a).unwrap_or(tp[a]).partial_cmp(&t_per(b).unwrap_or(tp[b])).unwrap()).unwrap();
            meas.push(metric_main("Mejor producto para el cuello", m.products[best].name.as_str()));
            headline = format!("{} deja más throughput por {u} del cuello de botella ({}).", m.products[best].name, fmt(tidy(t_per(best).unwrap_or(tp[best]))));
        }
        sol.push(metrics(meas));
        sol.push(text("Con la teoría de restricciones, el throughput (margen de contribución) es el precio menos los costos totalmente variables (la materia prima). La mano de obra y los costos generales son gasto de operación: no se restan por unidad."));
        sol.push(prod.clone().block());
        if k > 0 {
            sol.push(rt.block());
        }
        if o.steps {
            st.push(step("Throughput", "T = precio de venta − costo totalmente variable. Dividido por el tiempo que el producto ocupa el cuello de botella, da cuánto deja cada unidad de tiempo del recurso que limita la planta.", vec![prod.block()]));
        }
    }
    Ok(Report::new("toc", &m.name, if has_mix { Status::Optimal } else { Status::Solved }, headline)
        .section("solucion", "Solución", sol)
        .section("pasos", "Paso a paso", if st.is_empty() { vec![] } else { vec![steps(st)] })
        .data(data))
}

fn solve_kanban(m: &TocModel, o: &TocOptions) -> Result<Report, ModError> {
    if m.items.is_empty() {
        return invalid("hace falta al menos un artículo");
    }
    let u = &m.time_unit;
    let mut t = Table::new(Some("Contenedores kanban"), &["Artículo", "D", "L", "α", "C", "D·L·(1 + α) / C", "Contenedores N"]).left(0);
    let mut out = vec![];
    for it in &m.items {
        if it.container <= 0.0 {
            return invalid(format!("{}: el contenedor debe tener más de 0 unidades", it.name));
        }
        let a = if it.safety > 1.0 { it.safety / 100.0 } else { it.safety };
        let raw = it.demand * it.lead_time * (1.0 + a) / it.container;
        let nk = (raw - 1e-9).ceil().max(0.0);
        t.row(cells![&it.name, tidy(it.demand), tidy(it.lead_time), tidy(a), tidy(it.container), tidy(raw), nk]);
        out.push((it.name.clone(), tidy(raw), nk));
    }
    let headline = if out.len() == 1 {
        format!("{}: N = {} contenedores ({} sin redondear).", out[0].0, fmt(out[0].2), fmt(out[0].1))
    } else {
        format!("{} contenedores kanban en total para {} artículos.", fmt(out.iter().map(|x| x.2).sum()), out.len())
    };
    let mut st = vec![];
    if o.steps {
        st.push(steps(vec![step(
            "Número de kanbans",
            format!("N = D·L·(1 + α) / C: la demanda D por {u} durante el tiempo de reposición L, más el stock de seguridad α, repartida en contenedores de C unidades. Se redondea hacia arriba porque no hay medios contenedores."),
            vec![t.clone().block()],
        )]));
    }
    Ok(Report::new("toc", &m.name, Status::Solved, headline)
        .section("solucion", "Solución", vec![metrics(vec![metric_main("Contenedores", out.iter().map(|x| x.2).sum::<f64>())]), t.block()])
        .section("pasos", "Paso a paso", st)
        .data(json!({"items": out.iter().map(|x| json!({"name": x.0, "raw": x.1, "containers": x.2})).collect::<Vec<_>>()})))
}
