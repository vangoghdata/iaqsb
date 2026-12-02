//! JOB · Programación de trabajos (equivalente al módulo JOB de WinQSB y a los
//! entornos de LEKIN).
//!
//! - Una máquina: reglas de prioridad (FCFS, SPT, LPT, EDD, CR, MS, S/RO, WSPT,
//!   ATC…), montajes que dependen de la secuencia (como un agente viajero) y el
//!   óptimo exacto (ramificación y acotamiento o Held-Karp).
//! - Máquinas paralelas (idénticas o no relacionadas): reglas con asignación a la
//!   primera máquina libre, a la más rápida o a la que termina antes, y el óptimo
//!   por programación entera (HiGHS).
//! - Flujo (flow shop) y flujo flexible: Johnson (2 y 3 máquinas), CDS, Palmer,
//!   Gupta, Dannenbring, Hundal y Rajgopal, Ho y Chang, NEH, aleatoria y el
//!   óptimo de permutación por ramificación y acotamiento.
//! - Taller (job shop) y taller flexible: 17 reglas de despacho (y desempate),
//!   todas las reglas, generación aleatoria, cuello de botella móvil y el óptimo
//!   por programación disyuntiva (HiGHS).
//! - 23 medidas de desempeño (las 18 de WinQSB más las sumas de LEKIN y el
//!   tiempo total de montaje) y diagramas de Gantt.
//! - Archivos de WinQSB (.JOB) y de LEKIN (.job).

use iaqsb_core::solver::{self, Kind as VarKind, Model as MipModel, Params};
use iaqsb_core::winqsb::{num, parse_num, Reader, Writer};
use iaqsb_core::*;
use rand::{RngExt, SeedableRng};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum JobType {
    #[default]
    JobShop,
    FlowShop,
    SingleMachine,
    ParallelMachines,
}

fn one() -> f64 {
    1.0
}
fn one_u() -> u32 {
    1
}
fn is_one(x: &u32) -> bool {
    *x == 1
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Job {
    pub name: String,
    /// Taller: operaciones "tiempo/máquina" en orden, separadas por comas (p. ej. "12/1, 5/M3").
    #[serde(default)]
    pub operations: String,
    /// Una máquina: tiempo de proceso.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<f64>,
    #[serde(default)]
    pub ready: f64,
    #[serde(default)]
    pub due: Option<f64>,
    #[serde(default = "one")]
    pub weight: f64,
    /// Fecha del pedido (orden de llegada para FCFS); vacío = la de disponible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrival: Option<f64>,
    /// Operaciones que le faltan al trabajo (para S/RO); vacío = las de su ruta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_ops: Option<f64>,
    /// Índice de prioridad (menor = más urgente).
    #[serde(default)]
    pub priority: f64,
    /// Costo por unidad de tiempo esperando.
    #[serde(default)]
    pub idle_cost: f64,
    /// Costo por unidad de tiempo en proceso.
    #[serde(default)]
    pub busy_cost: f64,
    #[serde(default)]
    pub late_cost: f64,
    #[serde(default)]
    pub early_cost: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Machine {
    pub name: String,
    /// Máquinas iguales en este centro de trabajo (taller o flujo flexible).
    #[serde(default = "one_u", skip_serializing_if = "is_one")]
    pub count: u32,
    #[serde(default)]
    pub ready: f64,
    #[serde(default)]
    pub idle_cost: f64,
    #[serde(default)]
    pub busy_cost: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct JobModel {
    #[serde(default)]
    pub name: String,
    pub problem_type: JobType,
    #[serde(default = "minute")]
    pub time_unit: String,
    pub jobs: Vec<Job>,
    #[serde(default)]
    pub machines: Vec<Machine>,
    /// Flujo y máquinas paralelas: tiempos de proceso, trabajo × máquina (vacío
    /// en paralelas = el trabajo no se puede hacer en esa máquina).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub times: Vec<Vec<Option<f64>>>,
    /// Una máquina: tiempos de montaje que dependen de la secuencia (fila = trabajo
    /// anterior, columna = el que sigue; vacío = sin montaje).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setups: Vec<Vec<Option<f64>>>,
}

fn minute() -> String {
    "minuto".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    Fcfs,
    Lcfs,
    #[default]
    Spt,
    Lpt,
    Edd,
    Cr,
    Slack,
    SlackPerOp,
    Mwkr,
    Lwkr,
    Mopnr,
    Lopnr,
    Wspt,
    Atc,
    Sst,
    PriorityIndex,
    Random,
}

impl Rule {
    pub const ALL: [Rule; 17] = [
        Rule::Fcfs,
        Rule::Lcfs,
        Rule::Spt,
        Rule::Lpt,
        Rule::Edd,
        Rule::Cr,
        Rule::Slack,
        Rule::SlackPerOp,
        Rule::Mwkr,
        Rule::Lwkr,
        Rule::Mopnr,
        Rule::Lopnr,
        Rule::Wspt,
        Rule::Atc,
        Rule::Sst,
        Rule::PriorityIndex,
        Rule::Random,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Rule::Fcfs => "fcfs",
            Rule::Lcfs => "lcfs",
            Rule::Spt => "spt",
            Rule::Lpt => "lpt",
            Rule::Edd => "edd",
            Rule::Cr => "cr",
            Rule::Slack => "slack",
            Rule::SlackPerOp => "slack_per_op",
            Rule::Mwkr => "mwkr",
            Rule::Lwkr => "lwkr",
            Rule::Mopnr => "mopnr",
            Rule::Lopnr => "lopnr",
            Rule::Wspt => "wspt",
            Rule::Atc => "atc",
            Rule::Sst => "sst",
            Rule::PriorityIndex => "priority_index",
            Rule::Random => "random",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Rule::Fcfs => "FCFS (primero en llegar)",
            Rule::Lcfs => "LCFS (último en llegar)",
            Rule::Spt => "SPT (menor tiempo de proceso)",
            Rule::Lpt => "LPT (mayor tiempo de proceso)",
            Rule::Edd => "EDD (fecha de entrega más próxima)",
            Rule::Cr => "CR (razón crítica)",
            Rule::Slack => "MS (holgura mínima)",
            Rule::SlackPerOp => "S/RO (holgura por operación restante)",
            Rule::Mwkr => "MWKR (más trabajo restante)",
            Rule::Lwkr => "LWKR (menos trabajo restante)",
            Rule::Mopnr => "MOPNR (más operaciones restantes)",
            Rule::Lopnr => "LOPNR (menos operaciones restantes)",
            Rule::Wspt => "WSPT (tiempo de proceso / peso)",
            Rule::Atc => "ATC (costo aparente de tardanza)",
            Rule::Sst => "SST (menor tiempo de montaje)",
            Rule::PriorityIndex => "Índice de prioridad",
            Rule::Random => "Al azar",
        }
    }
    /// Nombre corto (para tablas).
    pub fn short(self) -> &'static str {
        self.label().split(" (").next().unwrap_or("")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum FlowMethod {
    #[default]
    Cds,
    Johnson,
    Palmer,
    Gupta,
    Dannenbring,
    HundalRajgopal,
    HoChang,
    Neh,
    AllHeuristics,
    Random,
    /// Óptimo de permutación (ramificación y acotamiento).
    Enumeration,
}

impl FlowMethod {
    pub const HEUR: [FlowMethod; 8] = [FlowMethod::Cds, FlowMethod::Johnson, FlowMethod::Palmer, FlowMethod::Gupta, FlowMethod::Dannenbring, FlowMethod::HundalRajgopal, FlowMethod::HoChang, FlowMethod::Neh];
    pub fn label(self) -> &'static str {
        match self {
            FlowMethod::Cds => "CDS (Campbell, Dudek y Smith)",
            FlowMethod::Johnson => "Johnson",
            FlowMethod::Palmer => "Palmer",
            FlowMethod::Gupta => "Gupta",
            FlowMethod::Dannenbring => "Dannenbring (acceso rápido)",
            FlowMethod::HundalRajgopal => "Hundal y Rajgopal",
            FlowMethod::HoChang => "Ho y Chang (mejora por intercambios)",
            FlowMethod::Neh => "NEH (Nawaz, Enscore y Ham)",
            FlowMethod::AllHeuristics => "Todas las heurísticas",
            FlowMethod::Random => "Generación aleatoria",
            FlowMethod::Enumeration => "Óptimo (ramificación y acotamiento)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum ShopMethod {
    #[default]
    Rule,
    AllRules,
    Random,
    ShiftingBottleneck,
    Optimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum MachineMethod {
    #[default]
    Rule,
    AllRules,
    Random,
    Optimal,
}

/// Máquinas paralelas: a qué máquina va cada trabajo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum Assign {
    /// Cuando una máquina queda libre, la regla elige entre los trabajos que esperan.
    #[default]
    FirstAvailable,
    /// Cada trabajo solo en la máquina donde su tiempo es menor.
    Fastest,
    /// Los trabajos, en el orden de la regla, van a la máquina donde terminan antes.
    EarliestFinish,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum Priorities {
    /// Se recalculan cada vez que una máquina queda libre.
    #[default]
    Dynamic,
    /// Se calculan una vez, al inicio.
    Static,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
pub enum Criterion {
    #[default]
    #[serde(rename = "cmax")]
    Cmax,
    #[serde(rename = "mc")]
    Mc,
    #[serde(rename = "mf")]
    Mf,
    #[serde(rename = "fmax")]
    Fmax,
    #[serde(rename = "mw")]
    Mw,
    #[serde(rename = "wmax")]
    Wmax,
    #[serde(rename = "ml")]
    Ml,
    #[serde(rename = "lmax")]
    Lmax,
    #[serde(rename = "mt")]
    Mt,
    #[serde(rename = "tmax")]
    Tmax,
    #[serde(rename = "me")]
    Me,
    #[serde(rename = "emax")]
    Emax,
    #[serde(rename = "nt")]
    Nt,
    #[serde(rename = "mu")]
    Mu,
    #[serde(rename = "wip")]
    Wip,
    #[serde(rename = "tjc")]
    Tjc,
    #[serde(rename = "tmc")]
    Tmc,
    #[serde(rename = "tc")]
    Tc,
    #[serde(rename = "tct")]
    Tct,
    #[serde(rename = "twc")]
    Twc,
    #[serde(rename = "tt")]
    Tt,
    #[serde(rename = "twt")]
    Twt,
    #[serde(rename = "tst")]
    Tst,
}

pub const CRITERIA: [(Criterion, &str, &str); 23] = [
    (Criterion::Cmax, "cmax", "Cmax: tiempo total (makespan)"),
    (Criterion::Mc, "mc", "MC: terminación media ponderada"),
    (Criterion::Mf, "mf", "MF: flujo medio ponderado"),
    (Criterion::Fmax, "fmax", "Fmax: flujo máximo"),
    (Criterion::Mw, "mw", "MW: espera media ponderada"),
    (Criterion::Wmax, "wmax", "Wmax: espera máxima"),
    (Criterion::Ml, "ml", "ML: retraso medio ponderado"),
    (Criterion::Lmax, "lmax", "Lmax: retraso máximo"),
    (Criterion::Mt, "mt", "MT: tardanza media ponderada"),
    (Criterion::Tmax, "tmax", "Tmax: tardanza máxima"),
    (Criterion::Me, "me", "ME: adelanto medio ponderado"),
    (Criterion::Emax, "emax", "Emax: adelanto máximo"),
    (Criterion::Nt, "nt", "NT: trabajos tardíos"),
    (Criterion::Mu, "mu", "MU: utilización media de las máquinas (se maximiza)"),
    (Criterion::Wip, "wip", "WIP: trabajo en proceso medio"),
    (Criterion::Tjc, "tjc", "TJC: costo total de los trabajos"),
    (Criterion::Tmc, "tmc", "TMC: costo total de las máquinas"),
    (Criterion::Tc, "tc", "TC: costo total"),
    (Criterion::Tct, "tct", "ΣC: suma de los tiempos de terminación"),
    (Criterion::Twc, "twc", "ΣwC: terminación total ponderada"),
    (Criterion::Tt, "tt", "ΣT: tardanza total"),
    (Criterion::Twt, "twt", "ΣwT: tardanza total ponderada"),
    (Criterion::Tst, "tst", "ΣS: tiempo total de montaje"),
];

fn crit_index(c: Criterion) -> usize {
    CRITERIA.iter().position(|x| x.0 == c).unwrap()
}
fn crit_code(c: Criterion) -> &'static str {
    CRITERIA[crit_index(c)].2.split(':').next().unwrap()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct JobOptions {
    pub steps: bool,
    pub criterion: Criterion,
    /// Taller: método.
    pub shop_method: ShopMethod,
    /// Una máquina y máquinas paralelas: método.
    pub machine_method: MachineMethod,
    pub rule: Rule,
    pub tie_breaker: Rule,
    pub priorities: Priorities,
    /// Parámetro de escala K de la regla ATC.
    pub atc_k: f64,
    pub assign: Assign,
    pub flow_method: FlowMethod,
    /// Una máquina con montajes: al final se vuelve a preparar el primer trabajo.
    pub cyclic: bool,
    /// Segundos como máximo para los métodos exactos.
    pub time_limit: f64,
    /// Una máquina y flujo: secuencia para evaluar (los trabajos en orden, separados
    /// por comas o flechas); vacío = la decide el método.
    pub sequence: String,
    pub schedules: u32,
    pub seed: u64,
}

impl Default for JobOptions {
    fn default() -> Self {
        JobOptions {
            steps: true,
            criterion: Criterion::Cmax,
            shop_method: ShopMethod::Rule,
            machine_method: MachineMethod::Rule,
            rule: Rule::Spt,
            tie_breaker: Rule::Fcfs,
            priorities: Priorities::Dynamic,
            atc_k: 2.0,
            assign: Assign::FirstAvailable,
            flow_method: FlowMethod::Cds,
            cyclic: false,
            time_limit: 30.0,
            sequence: String::new(),
            schedules: 1000,
            seed: 27437,
        }
    }
}

// ---------------------------------------------------------------- datos y programa

/// Operación: centro de trabajo y máquinas donde se puede hacer, con su tiempo.
#[derive(Clone)]
#[allow(dead_code)]
struct Op {
    wc: usize,
    alts: Vec<(usize, f64)>,
}

impl Op {
    fn pmin(&self) -> f64 {
        self.alts.iter().map(|a| a.1).fold(f64::INFINITY, f64::min)
    }
}

#[derive(Clone)]
#[allow(dead_code)]
struct Data {
    kind: JobType,
    names: Vec<String>,
    wcnames: Vec<String>,
    /// Máquinas (las de cada centro de trabajo, una por una).
    inst: Vec<String>,
    inst_wc: Vec<usize>,
    ops: Vec<Vec<Op>>,
    ready: Vec<f64>,
    due: Vec<Option<f64>>,
    weight: Vec<f64>,
    prio: Vec<f64>,
    arrival: Vec<f64>,
    rem_ops: Vec<Option<f64>>,
    jcost: Vec<[f64; 4]>,
    iready: Vec<f64>,
    icost: Vec<[f64; 2]>,
    /// Una máquina: montaje anterior × siguiente.
    setup: Option<Vec<Vec<f64>>>,
    cyclic: bool,
}

impl Data {
    fn n(&self) -> usize {
        self.names.len()
    }
    fn s(&self, a: Option<usize>, b: usize) -> f64 {
        match (&self.setup, a) {
            (Some(m), Some(a)) => m[a][b],
            _ => 0.0,
        }
    }
    fn ptot(&self, j: usize) -> f64 {
        self.ops[j].iter().map(Op::pmin).sum()
    }
    /// Cada centro de trabajo tiene una sola máquina y cada operación un solo lugar.
    fn classic(&self) -> bool {
        self.ops.iter().all(|o| o.iter().all(|x| x.alts.len() == 1)) && self.wcnames.len() == self.inst.len()
    }
}

/// Programa: para cada trabajo, (máquina, inicio, fin) de cada operación; y los montajes.
#[derive(Clone, Default)]
pub struct Sched {
    ops: Vec<Vec<(usize, f64, f64)>>,
    /// (máquina, inicio, fin, trabajo que sigue).
    setups: Vec<(usize, f64, f64, usize)>,
    /// Montaje para volver al primer trabajo (programación cíclica).
    return_setup: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Measures {
    pub v: [f64; 23],
}

fn measures(d: &Data, s: &Sched) -> Measures {
    let n = d.n();
    let ni = d.inst.len();
    let wsum: f64 = d.weight.iter().sum::<f64>().max(1e-12);
    let mut c = vec![0.0; n];
    let mut f = vec![0.0; n];
    let mut w = vec![0.0; n];
    let mut l = vec![0.0; n];
    let mut proc_t = vec![0.0; n];
    for j in 0..n {
        let p: f64 = s.ops[j].iter().map(|o| o.2 - o.1).sum();
        proc_t[j] = p;
        c[j] = s.ops[j].iter().map(|o| o.2).fold(d.ready[j], f64::max);
        f[j] = c[j] - d.ready[j];
        w[j] = f[j] - p;
        l[j] = d.due[j].map(|dd| c[j] - dd).unwrap_or(0.0);
    }
    let cmax = c.iter().cloned().fold(0.0, f64::max);
    let wmean = |v: &[f64]| (0..n).map(|j| d.weight[j] * v[j]).sum::<f64>() / wsum;
    let mx = |v: &[f64]| v.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let t: Vec<f64> = l.iter().map(|x| x.max(0.0)).collect();
    let e: Vec<f64> = l.iter().map(|x| (-x).max(0.0)).collect();
    let mut busy = vec![0.0; ni];
    for j in 0..n {
        for o in &s.ops[j] {
            busy[o.0] += o.2 - o.1;
        }
    }
    let mu = (0..ni).map(|k| if cmax > d.iready[k] { busy[k] / (cmax - d.iready[k]) } else { 0.0 }).sum::<f64>() / ni.max(1) as f64;
    let wip = if cmax > 0.0 { f.iter().sum::<f64>() / cmax } else { 0.0 };
    let tjc: f64 = (0..n).map(|j| d.jcost[j][0] * w[j] + d.jcost[j][1] * proc_t[j] + d.jcost[j][2] * t[j] + d.jcost[j][3] * e[j]).sum();
    let tmc: f64 = (0..ni).map(|k| d.icost[k][0] * (cmax - d.iready[k] - busy[k]).max(0.0) + d.icost[k][1] * busy[k]).sum();
    let nt = t.iter().filter(|x| **x > 1e-9).count() as f64;
    let tst = s.setups.iter().map(|x| x.2 - x.1).sum::<f64>() + s.return_setup;
    let tct: f64 = c.iter().sum();
    let twc: f64 = (0..n).map(|j| d.weight[j] * c[j]).sum();
    let tt: f64 = t.iter().sum();
    let twt: f64 = (0..n).map(|j| d.weight[j] * t[j]).sum();
    Measures { v: [cmax, wmean(&c), wmean(&f), mx(&f), wmean(&w), mx(&w), wmean(&l), mx(&l), wmean(&t), mx(&t), wmean(&e), mx(&e), nt, mu, wip, tjc, tmc, tjc + tmc, tct, twc, tt, twt, tst] }
}

fn score(m: &Measures, c: Criterion) -> f64 {
    let i = crit_index(c);
    if c == Criterion::Mu {
        -m.v[i]
    } else {
        m.v[i]
    }
}

/// Programa de una lista de trabajos: cada trabajo, en su turno, hace todas sus
/// operaciones en orden y cada una va a la máquina de su centro donde termina
/// antes (flujo, flujo flexible, una máquina con montajes y la lista de paralelas).
fn seq_sched(d: &Data, order: &[usize]) -> Sched {
    let mut ifree = d.iready.clone();
    let mut last: Vec<Option<usize>> = vec![None; d.inst.len()];
    let mut s = Sched { ops: vec![vec![]; d.n()], ..Default::default() };
    for &j in order {
        let mut t = d.ready[j];
        for op in &d.ops[j] {
            let mut best: Option<(f64, f64, usize, f64)> = None; // (fin, inicio, máquina, montaje)
            for &(i, p) in &op.alts {
                let su = d.s(last[i], j);
                let st = t.max(ifree[i] + su);
                if best.map(|b| st + p < b.0 - 1e-12).unwrap_or(true) {
                    best = Some((st + p, st, i, su));
                }
            }
            let (en, st, i, su) = best.unwrap();
            if su > 0.0 {
                s.setups.push((i, ifree[i], ifree[i] + su, j));
            }
            s.ops[j].push((i, st, en));
            ifree[i] = en;
            last[i] = Some(j);
            t = en;
        }
    }
    if d.cyclic && order.len() > 1 {
        s.return_setup = d.s(Some(order[order.len() - 1]), order[0]);
    }
    s
}

fn makespan(d: &Data, order: &[usize]) -> f64 {
    measures(d, &seq_sched(d, order)).v[0]
}

/// Regla de Johnson para dos "máquinas" con tiempos a y b.
fn johnson(a: &[f64], b: &[f64]) -> Vec<usize> {
    let n = a.len();
    let mut first: Vec<usize> = (0..n).filter(|&j| a[j] < b[j]).collect();
    let mut last: Vec<usize> = (0..n).filter(|&j| a[j] >= b[j]).collect();
    first.sort_by(|&x, &y| a[x].partial_cmp(&a[y]).unwrap().then(x.cmp(&y)));
    last.sort_by(|&x, &y| b[y].partial_cmp(&b[x]).unwrap().then(x.cmp(&y)));
    first.extend(last);
    first
}

/// Tiempos de las dos máquinas ficticias de Johnson.
fn johnson_ab(d: &Data) -> (Vec<f64>, Vec<f64>) {
    let n = d.n();
    let m = d.wcnames.len();
    let p = |j: usize, k: usize| d.ops[j][k].pmin();
    let half = m / 2;
    if m == 1 {
        ((0..n).map(|j| p(j, 0)).collect(), vec![0.0; n])
    } else if m == 2 {
        ((0..n).map(|j| p(j, 0)).collect(), (0..n).map(|j| p(j, 1)).collect())
    } else if m == 3 {
        ((0..n).map(|j| p(j, 0) + p(j, 1)).collect(), (0..n).map(|j| p(j, 1) + p(j, 2)).collect())
    } else {
        ((0..n).map(|j| (0..half).map(|k| p(j, k)).sum()).collect(), (0..n).map(|j| (m - half..m).map(|k| p(j, k)).sum()).collect())
    }
}

fn flow_heuristic(d: &Data, meth: FlowMethod) -> Vec<usize> {
    let n = d.n();
    let m = d.wcnames.len();
    let p = |j: usize, k: usize| d.ops[j][k].pmin();
    let sort_by_key = |key: &dyn Fn(usize) -> f64| {
        let mut o: Vec<usize> = (0..n).collect();
        o.sort_by(|&x, &y| key(x).partial_cmp(&key(y)).unwrap().then(x.cmp(&y)));
        o
    };
    match meth {
        FlowMethod::Johnson => {
            let (a, b) = johnson_ab(d);
            johnson(&a, &b)
        }
        FlowMethod::Palmer => sort_by_key(&|j| -(0..m).map(|k| (2.0 * (k + 1) as f64 - m as f64 - 1.0) * p(j, k)).sum::<f64>()),
        FlowMethod::HundalRajgopal => {
            let cands = [0.0, 1.0, -1.0].map(|shift: f64| sort_by_key(&|j| -(0..m).map(|k| (2.0 * (k + 1) as f64 - m as f64 - 1.0 + shift) * p(j, k)).sum::<f64>()));
            cands.into_iter().min_by(|x, y| makespan(d, x).partial_cmp(&makespan(d, y)).unwrap()).unwrap()
        }
        FlowMethod::Cds => {
            let mut best: Option<(f64, Vec<usize>)> = None;
            for k in 1..m.max(2) {
                let a: Vec<f64> = (0..n).map(|j| (0..k.min(m)).map(|q| p(j, q)).sum()).collect();
                let b: Vec<f64> = (0..n).map(|j| (m.saturating_sub(k)..m).map(|q| p(j, q)).sum()).collect();
                let o = johnson(&a, &b);
                let c = makespan(d, &o);
                if best.as_ref().map(|x| c < x.0 - 1e-12).unwrap_or(true) {
                    best = Some((c, o));
                }
            }
            best.unwrap().1
        }
        FlowMethod::Gupta => sort_by_key(&|j| {
            let e = if p(j, 0) < p(j, m - 1) { 1.0 } else { -1.0 };
            let mn = if m >= 2 { (0..m - 1).map(|k| p(j, k) + p(j, k + 1)).fold(f64::INFINITY, f64::min) } else { p(j, 0) };
            e / mn.max(1e-12)
        }),
        FlowMethod::Dannenbring => {
            let a: Vec<f64> = (0..n).map(|j| (0..m).map(|k| (m - k) as f64 * p(j, k)).sum()).collect();
            let b: Vec<f64> = (0..n).map(|j| (0..m).map(|k| (k + 1) as f64 * p(j, k)).sum()).collect();
            johnson(&a, &b)
        }
        FlowMethod::HoChang => {
            let mut o = flow_heuristic(d, FlowMethod::Cds);
            let mut cur = makespan(d, &o);
            loop {
                let mut improved = false;
                for i in 0..n {
                    for j in i + 1..n {
                        o.swap(i, j);
                        let c = makespan(d, &o);
                        if c < cur - 1e-12 {
                            cur = c;
                            improved = true;
                        } else {
                            o.swap(i, j);
                        }
                    }
                }
                if !improved {
                    break;
                }
            }
            o
        }
        FlowMethod::Neh => {
            let mut by_total: Vec<usize> = (0..n).collect();
            by_total.sort_by(|&x, &y| {
                let tx: f64 = (0..m).map(|k| p(x, k)).sum();
                let ty: f64 = (0..m).map(|k| p(y, k)).sum();
                ty.partial_cmp(&tx).unwrap().then(x.cmp(&y))
            });
            let mut seq: Vec<usize> = vec![];
            for &j in &by_total {
                let mut best = (f64::INFINITY, 0);
                for pos in 0..=seq.len() {
                    let mut t = seq.clone();
                    t.insert(pos, j);
                    let c = makespan(d, &t);
                    if c < best.0 - 1e-12 {
                        best = (c, pos);
                    }
                }
                seq.insert(best.1, j);
            }
            seq
        }
        _ => (0..n).collect(),
    }
}

// ---------------------------------------------------------------- reglas y despacho

struct KeyCtx {
    t: f64,
    pbar: f64,
    sbar: f64,
    k: f64,
}

/// Clave de prioridad (menor = primero) de la regla para la operación k del trabajo j,
/// con tiempo p en la máquina elegida y montaje s.
#[allow(clippy::too_many_arguments)]
fn rule_key(rule: Rule, d: &Data, j: usize, k: usize, arrived: f64, rnd: f64, p: f64, s: f64, c: &KeyCtx) -> f64 {
    let t = c.t;
    let rem_work: f64 = p + d.ops[j][k + 1..].iter().map(Op::pmin).sum::<f64>();
    let rem_ops = d.rem_ops[j].map(|r| (r - k as f64).max(1.0)).unwrap_or((d.ops[j].len() - k) as f64);
    let due = d.due[j].unwrap_or(f64::INFINITY);
    let slack = due - t - rem_work;
    match rule {
        Rule::Fcfs => arrived,
        Rule::Lcfs => -arrived,
        Rule::Spt => p,
        Rule::Lpt => -p,
        Rule::Edd => due,
        Rule::Cr => {
            if rem_work > 0.0 {
                (due - t) / rem_work
            } else {
                f64::INFINITY
            }
        }
        Rule::Slack => slack,
        Rule::SlackPerOp => slack / rem_ops,
        Rule::Mwkr => -rem_work,
        Rule::Lwkr => rem_work,
        Rule::Mopnr => -rem_ops,
        Rule::Lopnr => rem_ops,
        Rule::Wspt => p / d.weight[j].max(1e-12),
        Rule::Atc => {
            let k = c.k.max(1e-9);
            let mut i = d.weight[j] / p.max(1e-9) * (-((due - p - t).max(0.0)) / (k * c.pbar.max(1e-9))).exp();
            if c.sbar > 1e-12 {
                i *= (-s / (k * c.sbar)).exp();
            }
            -i
        }
        Rule::Sst => s,
        Rule::PriorityIndex => d.prio[j],
        Rule::Random => rnd,
    }
}

#[derive(Clone, Copy)]
struct DispOpts {
    rule: Rule,
    tie: Rule,
    stat: bool,
    k: f64,
    assign: Assign,
}

/// Despacho sin retrasos innecesarios: cuando una máquina puede empezar, elige
/// entre las operaciones disponibles para ella con la regla (y el desempate).
fn dispatch(d: &Data, o: DispOpts, rng: &mut rand_chacha::ChaCha8Rng, trace: &mut Vec<Vec<String>>, trace_n: usize) -> Sched {
    let n = d.n();
    // con «la más rápida», cada operación solo puede ir a sus máquinas más rápidas
    let alts = |j: usize, k: usize| -> Vec<(usize, f64)> {
        let op = &d.ops[j][k];
        if o.assign == Assign::Fastest {
            let m = op.pmin();
            op.alts.iter().filter(|a| a.1 <= m + 1e-12).cloned().collect()
        } else {
            op.alts.clone()
        }
    };
    let t0 = d.ready.iter().cloned().fold(f64::INFINITY, f64::min).min(d.iready.iter().cloned().fold(f64::INFINITY, f64::min));
    let mut next = vec![0usize; n];
    let mut jfree = d.ready.clone();
    let mut ifree = d.iready.clone();
    let mut last: Vec<Option<usize>> = vec![None; d.inst.len()];
    let mut first: Vec<Option<usize>> = vec![None; d.inst.len()];
    let mut s = Sched { ops: vec![vec![]; n], ..Default::default() };
    let rnd: Vec<f64> = (0..n).map(|_| rng.random()).collect();
    let rnd2: Vec<f64> = (0..n).map(|_| rng.random()).collect();
    loop {
        let mut best_t = f64::INFINITY;
        let mut best_i = usize::MAX;
        for j in 0..n {
            if next[j] < d.ops[j].len() {
                for (i, _) in alts(j, next[j]) {
                    let st = jfree[j].max(ifree[i]);
                    if st < best_t - 1e-12 || (st <= best_t + 1e-12 && i < best_i) {
                        best_t = st;
                        best_i = i;
                    }
                }
            }
        }
        if best_i == usize::MAX {
            break;
        }
        let (t, i) = (best_t, best_i);
        let cands: Vec<(usize, f64)> = (0..n).filter(|&j| next[j] < d.ops[j].len() && jfree[j] <= t + 1e-12).filter_map(|j| alts(j, next[j]).iter().find(|a| a.0 == i).map(|a| (j, a.1))).collect();
        let pbar = cands.iter().map(|c| c.1).sum::<f64>() / cands.len().max(1) as f64;
        let sbar = cands.iter().map(|c| d.s(last[i], c.0)).sum::<f64>() / cands.len().max(1) as f64;
        let ctx = KeyCtx { t: if o.stat { t0 } else { t }, pbar, sbar, k: o.k };
        let key = |j: usize, p: f64, r: Rule, rv: &[f64]| {
            let arrived = if next[j] == 0 { d.arrival[j] } else { jfree[j] };
            rule_key(r, d, j, next[j], arrived, rv[j], p, d.s(last[i], j), &ctx)
        };
        let &(pick, p) = cands
            .iter()
            .min_by(|a, b| {
                key(a.0, a.1, o.rule, &rnd)
                    .partial_cmp(&key(b.0, b.1, o.rule, &rnd))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(key(a.0, a.1, o.tie, &rnd2).partial_cmp(&key(b.0, b.1, o.tie, &rnd2)).unwrap_or(std::cmp::Ordering::Equal))
                    .then(a.0.cmp(&b.0))
            })
            .unwrap();
        if trace.len() < trace_n {
            let ks = cands.iter().map(|c| format!("{} ({})", d.names[c.0], fmt(tidy(key(c.0, c.1, o.rule, &rnd))))).collect::<Vec<_>>().join(", ");
            trace.push(vec![fmt(tidy(t)), d.inst[i].clone(), ks, d.names[pick].clone()]);
        }
        let su = d.s(last[i], pick);
        if su > 0.0 {
            s.setups.push((i, t, t + su, pick));
        }
        let st = t + su;
        s.ops[pick].push((i, st, st + p));
        jfree[pick] = st + p;
        ifree[i] = st + p;
        if first[i].is_none() {
            first[i] = Some(pick);
        }
        last[i] = Some(pick);
        next[pick] += 1;
    }
    if d.cyclic {
        if let (Some(a), Some(b)) = (last[0], first[0]) {
            if a != b {
                s.return_setup = d.s(Some(a), b);
            }
        }
    }
    s
}

/// Orden de los trabajos según la regla, calculada una vez al inicio.
fn static_order(d: &Data, o: DispOpts, rng: &mut rand_chacha::ChaCha8Rng) -> Vec<usize> {
    let n = d.n();
    let t0 = d.ready.iter().cloned().fold(f64::INFINITY, f64::min);
    let pbar = (0..n).map(|j| d.ops[j][0].pmin()).sum::<f64>() / n.max(1) as f64;
    let ctx = KeyCtx { t: t0, pbar, sbar: 0.0, k: o.k };
    let rnd: Vec<f64> = (0..n).map(|_| rng.random()).collect();
    let rnd2: Vec<f64> = (0..n).map(|_| rng.random()).collect();
    let key = |j: usize, r: Rule, rv: &[f64]| rule_key(r, d, j, 0, d.arrival[j], rv[j], d.ops[j][0].pmin(), 0.0, &ctx);
    let mut ord: Vec<usize> = (0..n).collect();
    ord.sort_by(|&a, &b| {
        key(a, o.rule, &rnd)
            .partial_cmp(&key(b, o.rule, &rnd))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(key(a, o.tie, &rnd2).partial_cmp(&key(b, o.tie, &rnd2)).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.cmp(&b))
    });
    ord
}

/// Programa con una regla, según el tipo de problema y la asignación.
fn rule_sched(d: &Data, o: DispOpts, rng: &mut rand_chacha::ChaCha8Rng, trace: &mut Vec<Vec<String>>, trace_n: usize) -> Sched {
    if d.kind == JobType::ParallelMachines && o.assign == Assign::EarliestFinish {
        let ord = static_order(d, o, rng);
        seq_sched(d, &ord)
    } else {
        dispatch(d, o, rng, trace, trace_n)
    }
}

// ---------------------------------------------------------------- óptimo de una secuencia

#[derive(Clone, Copy, PartialEq)]
enum CritKind {
    Sum,
    Max,
    Setup,
    Other,
}

fn crit_kind(c: Criterion) -> CritKind {
    use Criterion::*;
    match c {
        Cmax | Fmax | Wmax | Lmax | Tmax => CritKind::Max,
        Mc | Mf | Mw | Ml | Mt | Nt | Tct | Twc | Tt | Twt => CritKind::Sum,
        Tst => CritKind::Setup,
        _ => CritKind::Other,
    }
}

/// Aporte del trabajo j que termina en cj al criterio (suma o máximo).
fn contrib(c: Criterion, d: &Data, j: usize, cj: f64, ptot: f64, wsum: f64) -> f64 {
    use Criterion::*;
    let w = d.weight[j];
    let r = d.ready[j];
    let l = d.due[j].map(|dd| cj - dd).unwrap_or(0.0);
    let t = l.max(0.0);
    match c {
        Cmax => cj,
        Mc => w * cj / wsum,
        Mf => w * (cj - r) / wsum,
        Fmax => cj - r,
        Mw => w * (cj - r - ptot) / wsum,
        Wmax => cj - r - ptot,
        Ml => w * l / wsum,
        Lmax => l,
        Mt => w * t / wsum,
        Tmax => t,
        Nt => {
            if t > 1e-9 {
                1.0
            } else {
                0.0
            }
        }
        Tct => cj,
        Twc => w * cj,
        Tt => t,
        Twt => w * t,
        _ => 0.0,
    }
}

/// Ramificación y acotamiento sobre las permutaciones (una máquina o flujo con
/// una máquina por etapa): la parte ya programada da un valor exacto y cada
/// trabajo que falta, una cota de su terminación.
struct PermBnb<'a> {
    d: &'a Data,
    crit: Criterion,
    kind: CritKind,
    wsum: f64,
    p: Vec<Vec<f64>>,
    ptot: Vec<f64>,
    tail: Vec<Vec<f64>>,
    min_in: Vec<f64>,
    best: f64,
    best_seq: Vec<usize>,
    nodes: u64,
    deadline: Instant,
    aborted: bool,
}

impl<'a> PermBnb<'a> {
    fn new(d: &'a Data, crit: Criterion, limit: f64) -> PermBnb<'a> {
        let n = d.n();
        let m = d.wcnames.len();
        let p: Vec<Vec<f64>> = (0..n).map(|j| (0..m).map(|k| d.ops[j][k].pmin()).collect()).collect();
        let tail = (0..n).map(|j| (0..m).map(|k| p[j][k + 1..].iter().sum()).collect()).collect();
        // menor montaje para llegar a cada trabajo desde otro
        let min_in = (0..n)
            .map(|j| {
                let v = (0..n).filter(|&i| i != j).map(|i| d.s(Some(i), j)).fold(f64::INFINITY, f64::min);
                if v.is_finite() {
                    v
                } else {
                    0.0
                }
            })
            .collect();
        PermBnb {
            d,
            crit,
            kind: crit_kind(crit),
            wsum: d.weight.iter().sum::<f64>().max(1e-12),
            ptot: (0..n).map(|j| d.ptot(j)).collect(),
            p,
            tail,
            min_in,
            best: f64::INFINITY,
            best_seq: vec![],
            nodes: 0,
            deadline: Instant::now() + Duration::from_secs_f64(limit.clamp(0.1, 3600.0)),
            aborted: false,
        }
    }

    fn value(&self, seq: &[usize]) -> f64 {
        score(&measures(self.d, &seq_sched(self.d, seq)), self.crit)
    }

    fn offer(&mut self, seq: &[usize]) {
        let v = self.value(seq);
        if v < self.best - 1e-9 {
            self.best = v;
            self.best_seq = seq.to_vec();
        }
    }

    fn bound(&self, nf: &[f64], used: &[bool], acc: f64) -> f64 {
        let n = self.p.len();
        let m = nf.len();
        match self.kind {
            CritKind::Other => f64::NEG_INFINITY,
            CritKind::Setup => acc + (0..n).filter(|&r| !used[r]).map(|r| self.min_in[r]).sum::<f64>(),
            CritKind::Sum | CritKind::Max => {
                let mut b = acc;
                let mut sum_k = vec![0.0; m];
                let mut min_tail = vec![f64::INFINITY; m];
                let mut any = false;
                for r in (0..n).filter(|&r| !used[r]) {
                    any = true;
                    let mut lbc = self.d.ready[r] + self.min_in[r] + self.ptot[r];
                    for k in 0..m {
                        let extra = if k == 0 { self.min_in[r] } else { 0.0 };
                        lbc = lbc.max(nf[k] + extra + self.p[r][k] + self.tail[r][k]);
                        sum_k[k] += self.p[r][k] + extra;
                        min_tail[k] = min_tail[k].min(self.tail[r][k]);
                    }
                    let v = contrib(self.crit, self.d, r, lbc, self.ptot[r], self.wsum);
                    if self.kind == CritKind::Sum {
                        b += v;
                    } else {
                        b = b.max(v);
                    }
                }
                if any && self.crit == Criterion::Cmax {
                    for k in 0..m {
                        b = b.max(nf[k] + sum_k[k] + min_tail[k]);
                    }
                }
                b
            }
        }
    }

    fn dfs(&mut self, seq: &mut Vec<usize>, used: &mut Vec<bool>, free: &[f64], last: Option<usize>, acc: f64) {
        let n = self.p.len();
        if seq.len() == n {
            let v = match self.kind {
                CritKind::Other => self.value(seq),
                CritKind::Setup => acc + if self.d.cyclic && n > 1 { self.d.s(Some(seq[n - 1]), seq[0]) } else { 0.0 },
                _ => acc,
            };
            if v < self.best - 1e-9 {
                self.best = v;
                self.best_seq = seq.clone();
            }
            return;
        }
        self.nodes += 1;
        if self.nodes % 2048 == 0 && Instant::now() > self.deadline {
            self.aborted = true;
        }
        if self.aborted {
            return;
        }
        let m = free.len();
        let mut cands: Vec<(f64, usize, Vec<f64>, f64)> = vec![];
        for j in 0..n {
            if used[j] {
                continue;
            }
            let su = self.d.s(last, j);
            let mut nf = free.to_vec();
            let mut t = self.d.ready[j];
            for k in 0..m {
                let st = if k == 0 { (free[0] + su).max(t) } else { t.max(free[k]) };
                t = st + self.p[j][k];
                nf[k] = t;
            }
            let v = contrib(self.crit, self.d, j, t, self.ptot[j], self.wsum);
            let acc2 = match self.kind {
                CritKind::Sum => acc + v,
                CritKind::Max => acc.max(v),
                CritKind::Setup => acc + su,
                CritKind::Other => 0.0,
            };
            used[j] = true;
            let lb = self.bound(&nf, used, acc2);
            used[j] = false;
            if self.kind != CritKind::Other && lb >= self.best - 1e-9 {
                continue;
            }
            cands.push((lb, j, nf, acc2));
        }
        cands.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
        for (lb, j, nf, acc2) in cands {
            if self.kind != CritKind::Other && lb >= self.best - 1e-9 {
                break;
            }
            used[j] = true;
            seq.push(j);
            self.dfs(seq, used, &nf, Some(j), acc2);
            seq.pop();
            used[j] = false;
        }
    }

    /// Mejor secuencia; true si se probó que es óptima.
    fn run(mut self, starts: &[Vec<usize>]) -> (Vec<usize>, bool, u64) {
        for s in starts {
            self.offer(s);
        }
        let n = self.p.len();
        let m = self.d.wcnames.len();
        let start = self.d.iready.iter().take(m).cloned().collect::<Vec<_>>();
        let mut seq = vec![];
        let mut used = vec![false; n];
        self.dfs(&mut seq, &mut used, &start, None, if self.kind == CritKind::Max { f64::NEG_INFINITY } else { 0.0 });
        let ok = !self.aborted;
        (self.best_seq, ok, self.nodes)
    }
}

/// Held-Karp: secuencia con el menor tiempo total de montaje (camino o ciclo).
fn held_karp(d: &Data) -> Vec<usize> {
    let n = d.n();
    if n <= 1 {
        return (0..n).collect();
    }
    let full = 1usize << n;
    let inf = f64::INFINITY;
    let mut dp = vec![inf; full * n];
    let mut par = vec![usize::MAX; full * n];
    let starts: Vec<usize> = if d.cyclic { vec![0] } else { (0..n).collect() };
    for &s in &starts {
        dp[(1 << s) * n + s] = 0.0;
    }
    for mask in 1..full {
        for last in 0..n {
            let cur = dp[mask * n + last];
            if !cur.is_finite() || mask & (1 << last) == 0 {
                continue;
            }
            for nx in 0..n {
                if mask & (1 << nx) != 0 {
                    continue;
                }
                let nm = mask | (1 << nx);
                let v = cur + d.s(Some(last), nx);
                if v < dp[nm * n + nx] - 1e-12 {
                    dp[nm * n + nx] = v;
                    par[nm * n + nx] = last;
                }
            }
        }
    }
    let mask = full - 1;
    let mut best = (inf, 0);
    for last in 0..n {
        let v = dp[mask * n + last] + if d.cyclic { d.s(Some(last), 0) } else { 0.0 };
        if v < best.0 - 1e-12 {
            best = (v, last);
        }
    }
    let mut seq = vec![];
    let (mut m, mut l) = (mask, best.1);
    while l != usize::MAX {
        seq.push(l);
        let p = par[m * n + l];
        m &= !(1 << l);
        l = p;
    }
    seq.reverse();
    seq
}

/// Óptimo de una secuencia (una máquina o flujo de permutación).
fn seq_optimum(d: &Data, crit: Criterion, limit: f64, starts: &[Vec<usize>]) -> Result<(Vec<usize>, bool, String), ModError> {
    let n = d.n();
    if !d.classic() {
        return invalid("el óptimo exacto de una secuencia es para centros con una sola máquina; con varias máquinas iguales usa las heurísticas");
    }
    let no_release = d.ready.iter().all(|r| *r <= d.ready[0] + 1e-12);
    if d.setup.is_some() && n <= 18 && (crit == Criterion::Tst || (crit == Criterion::Cmax && no_release && !d.cyclic)) {
        return Ok((held_karp(d), true, format!("programación dinámica de Held-Karp (agente viajero) sobre {n} trabajos")));
    }
    if crit_kind(crit) == CritKind::Other && n > 10 {
        return invalid(format!("para {} el óptimo exacto revisa todas las secuencias y admite hasta 10 trabajos; usa otro criterio o una heurística", crit_code(crit)));
    }
    let (seq, ok, nodes) = PermBnb::new(d, crit, limit).run(starts);
    let how = if ok { format!("ramificación y acotamiento ({nodes} nodos)") } else { format!("ramificación y acotamiento detenida a los {} s ({nodes} nodos): la mejor encontrada", fmt(limit)) };
    Ok((seq, ok, how))
}

// ---------------------------------------------------------------- óptimo por programación entera

/// Programación disyuntiva con HiGHS (taller, taller flexible y máquinas paralelas).
fn mip_optimum(d: &Data, crit: Criterion, limit: f64, warm: Option<&Sched>) -> Result<(Sched, bool, String), ModError> {
    use Criterion::*;
    if !matches!(crit, Cmax | Mc | Mf | Fmax | Mw | Wmax | Ml | Lmax | Mt | Tmax | Nt | Tct | Twc | Tt | Twt) {
        return invalid(format!("el óptimo por programación entera está para criterios que crecen con las terminaciones (Cmax, ΣC, ΣT, Tmax, NT…), no para {}", crit_code(crit)));
    }
    if d.setup.is_some() {
        return invalid("con tiempos de montaje usa el óptimo de una máquina");
    }
    let n = d.n();
    let wsum: f64 = d.weight.iter().sum::<f64>().max(1e-12);
    let big: f64 = d.ready.iter().cloned().fold(0.0, f64::max) + d.iready.iter().cloned().fold(0.0, f64::max) + d.ops.iter().flatten().map(|o| o.alts.iter().map(|a| a.1).fold(0.0, f64::max)).sum::<f64>() + 1.0;
    let mut m = MipModel { name: "programacion".into(), ..Default::default() };
    // inicio de cada operación y variables de asignación
    let mut sv: Vec<Vec<usize>> = vec![];
    let mut xv: Vec<Vec<Vec<Option<usize>>>> = vec![]; // por alternativa
    for j in 0..n {
        let mut sj = vec![];
        let mut xj = vec![];
        for (k, op) in d.ops[j].iter().enumerate() {
            sj.push(m.add_col(format!("S_{j}_{k}"), 0.0, if k == 0 { d.ready[j] } else { 0.0 }, f64::INFINITY, VarKind::Continuous));
            if op.alts.len() > 1 {
                let xs: Vec<Option<usize>> = op.alts.iter().map(|a| Some(m.add_col(format!("x_{j}_{k}_{}", a.0), 0.0, 0.0, 1.0, VarKind::Binary))).collect();
                m.add_row(format!("asignar_{j}_{k}"), xs.iter().map(|x| (x.unwrap(), 1.0)).collect(), 1.0, 1.0);
                xj.push(xs);
            } else {
                xj.push(vec![None]);
            }
        }
        sv.push(sj);
        xv.push(xj);
    }
    // P_o como expresión: Σ x·p (o p si no hay elección)
    let pexpr = |j: usize, k: usize| -> (Vec<(usize, f64)>, f64) {
        let op = &d.ops[j][k];
        if op.alts.len() == 1 {
            (vec![], op.alts[0].1)
        } else {
            (op.alts.iter().zip(&xv[j][k]).map(|(a, x)| (x.unwrap(), a.1)).collect(), 0.0)
        }
    };
    // precedencias
    for j in 0..n {
        for k in 0..d.ops[j].len() {
            // la máquina debe estar disponible
            for (a, x) in d.ops[j][k].alts.iter().zip(&xv[j][k]) {
                let r = d.iready[a.0];
                if r > 0.0 {
                    match x {
                        Some(x) => m.add_row(format!("disp_{j}_{k}_{}", a.0), vec![(sv[j][k], 1.0), (*x, -r)], 0.0, f64::INFINITY),
                        None => m.add_row(format!("disp_{j}_{k}"), vec![(sv[j][k], 1.0)], r, f64::INFINITY),
                    };
                }
            }
            if k + 1 < d.ops[j].len() {
                let (mut c, cst) = pexpr(j, k);
                c.iter_mut().for_each(|x| x.1 = -x.1);
                c.push((sv[j][k + 1], 1.0));
                c.push((sv[j][k], -1.0));
                m.add_row(format!("prec_{j}_{k}"), c, cst, f64::INFINITY);
            }
        }
    }
    // disyuntivas: dos operaciones de trabajos distintos que pueden caer en la misma máquina
    let mut pairs = 0usize;
    let flat: Vec<(usize, usize)> = (0..n).flat_map(|j| (0..d.ops[j].len()).map(move |k| (j, k))).collect();
    for a in 0..flat.len() {
        for b in a + 1..flat.len() {
            let (j1, k1) = flat[a];
            let (j2, k2) = flat[b];
            if j1 == j2 {
                continue;
            }
            let shared: Vec<(usize, usize, f64, f64)> = d.ops[j1][k1]
                .alts
                .iter()
                .enumerate()
                .filter_map(|(ia, x)| d.ops[j2][k2].alts.iter().position(|y| y.0 == x.0).map(|ib| (ia, ib, x.1, d.ops[j2][k2].alts[ib].1)))
                .collect();
            if shared.is_empty() {
                continue;
            }
            pairs += 1;
            let y = m.add_col(format!("y_{j1}_{k1}_{j2}_{k2}"), 0.0, 0.0, 1.0, VarKind::Binary);
            for (ia, ib, p1, p2) in shared {
                // S2 ≥ S1 + p1 − M(1 − y) − M(2 − x1 − x2)
                let mut c = vec![(sv[j2][k2], 1.0), (sv[j1][k1], -1.0), (y, -big)];
                let mut lo = p1 - big;
                let mut c2 = vec![(sv[j1][k1], 1.0), (sv[j2][k2], -1.0), (y, big)];
                let mut lo2 = p2;
                for (x, _) in [(xv[j1][k1][ia], 0), (xv[j2][k2][ib], 0)] {
                    if let Some(x) = x {
                        c.push((x, -big));
                        c2.push((x, -big));
                        lo -= big;
                        lo2 -= big;
                    }
                }
                m.add_row(format!("d1_{j1}_{k1}_{j2}_{k2}"), c, lo, f64::INFINITY);
                m.add_row(format!("d2_{j1}_{k1}_{j2}_{k2}"), c2, lo2, f64::INFINITY);
            }
        }
    }
    // terminación de cada trabajo: C_j = S_last + P_last
    let cexpr = |j: usize| -> (Vec<(usize, f64)>, f64) {
        let k = d.ops[j].len() - 1;
        let (mut c, cst) = pexpr(j, k);
        c.push((sv[j][k], 1.0));
        (c, cst)
    };
    let ptexpr = |j: usize| -> (Vec<(usize, f64)>, f64) {
        let mut c = vec![];
        let mut cst = 0.0;
        for k in 0..d.ops[j].len() {
            let (a, b) = pexpr(j, k);
            c.extend(a);
            cst += b;
        }
        (c, cst)
    };
    let add_obj = |m: &mut MipModel, coefs: &[(usize, f64)], f: f64| {
        for &(v, a) in coefs {
            m.cols[v].cost += f * a;
        }
    };
    let kind = crit_kind(crit);
    if kind == CritKind::Max {
        let z = m.add_col("Z", 1.0, f64::NEG_INFINITY, f64::INFINITY, VarKind::Continuous);
        for j in 0..n {
            let (mut c, cst) = cexpr(j);
            // Z ≥ g_j(C_j)
            let shift = match crit {
                Cmax => 0.0,
                Fmax => -d.ready[j],
                Wmax => {
                    let (pt, pc) = ptexpr(j);
                    for (v, a) in pt {
                        c.push((v, -a));
                    }
                    -d.ready[j] - pc
                }
                Lmax | Tmax => match d.due[j] {
                    Some(dd) => -dd,
                    None => {
                        m.add_row(format!("z0_{j}"), vec![(z, 1.0)], 0.0, f64::INFINITY);
                        continue;
                    }
                },
                _ => 0.0,
            };
            c.push((z, -1.0));
            m.add_row(format!("z_{j}"), c, f64::NEG_INFINITY, -(cst + shift));
            if crit == Tmax {
                m.add_row(format!("z0_{j}"), vec![(z, 1.0)], 0.0, f64::INFINITY);
            }
        }
    } else {
        for j in 0..n {
            let w = d.weight[j];
            let (c, cst) = cexpr(j);
            match crit {
                Mc | Mf | Ml | Tct | Twc => {
                    let f = match crit {
                        Mc | Mf | Ml => w / wsum,
                        Twc => w,
                        _ => 1.0,
                    };
                    add_obj(&mut m, &c, f);
                    m.offset += f * cst;
                    m.offset -= match crit {
                        Mf => f * d.ready[j],
                        Ml => f * d.due[j].unwrap_or(0.0),
                        _ => 0.0,
                    };
                    if crit == Ml && d.due[j].is_none() {
                        // sin fecha, el retraso cuenta 0
                        add_obj(&mut m, &c, -f);
                        m.offset -= f * cst;
                    }
                }
                Mw => {
                    let f = w / wsum;
                    add_obj(&mut m, &c, f);
                    m.offset += f * (cst - d.ready[j]);
                    let (pt, pc) = ptexpr(j);
                    add_obj(&mut m, &pt, -f);
                    m.offset -= f * pc;
                }
                Mt | Tt | Twt => {
                    if let Some(dd) = d.due[j] {
                        let f = match crit {
                            Mt => w / wsum,
                            Twt => w,
                            _ => 1.0,
                        };
                        let t = m.add_col(format!("T_{j}"), f, 0.0, f64::INFINITY, VarKind::Continuous);
                        let mut r = c.iter().map(|x| (x.0, -x.1)).collect::<Vec<_>>();
                        r.push((t, 1.0));
                        m.add_row(format!("tard_{j}"), r, cst - dd, f64::INFINITY);
                    }
                }
                Nt => {
                    if let Some(dd) = d.due[j] {
                        let u = m.add_col(format!("U_{j}"), 1.0, 0.0, 1.0, VarKind::Binary);
                        let mut r = c.clone();
                        r.push((u, -big));
                        m.add_row(format!("tarde_{j}"), r, f64::NEG_INFINITY, dd - cst + 1e-6);
                    }
                }
                _ => {}
            }
        }
    }
    // arranque: el mejor programa de las heurísticas
    let start = warm.map(|w| {
        let mut st = std::collections::BTreeMap::new();
        for j in 0..n {
            for (k, o) in w.ops[j].iter().enumerate() {
                st.insert(format!("S_{j}_{k}"), o.1);
                if d.ops[j][k].alts.len() > 1 {
                    for a in &d.ops[j][k].alts {
                        st.insert(format!("x_{j}_{k}_{}", a.0), if a.0 == o.0 { 1.0 } else { 0.0 });
                    }
                }
            }
        }
        for a in 0..flat.len() {
            for b in a + 1..flat.len() {
                let (j1, k1) = flat[a];
                let (j2, k2) = flat[b];
                if j1 != j2 {
                    st.insert(format!("y_{j1}_{k1}_{j2}_{k2}"), if w.ops[j1][k1].1 <= w.ops[j2][k2].1 { 1.0 } else { 0.0 });
                }
            }
        }
        st
    });
    let sol = solver::solve(&m, &Params { time_limit: Some(limit.clamp(0.5, 3600.0)), start, ..Default::default() });
    if !sol.has_solution {
        return invalid(format!("el motor no encontró un programa en {} s ({})", fmt(limit), sol.message));
    }
    let mut s = Sched { ops: vec![vec![]; n], ..Default::default() };
    for j in 0..n {
        for (k, op) in d.ops[j].iter().enumerate() {
            let st = (sol.x[sv[j][k]] * 1e4).round() / 1e4;
            let (i, p) = if op.alts.len() == 1 { op.alts[0] } else { op.alts.iter().zip(&xv[j][k]).max_by(|a, b| sol.x[a.1.unwrap()].partial_cmp(&sol.x[b.1.unwrap()]).unwrap()).map(|(a, _)| *a).unwrap() };
            s.ops[j].push((i, st, st + p));
        }
    }
    let ok = sol.status == solver::Status::Optimal;
    if let Some(w) = warm {
        if !ok && score(&measures(d, w), crit) < score(&measures(d, &s), crit) - 1e-9 {
            return Ok((w.clone(), false, format!("programación entera con {}: en {} s no mejoró el mejor programa de las reglas (brecha {}), que es el que se muestra", sol.solver, fmt(limit), sol.gap.map(|g| format!("{} %", fmt(tidy(100.0 * g)))).unwrap_or("desconocida".into()))));
        }
    }
    let how = format!(
        "programación entera (disyuntiva) con {}: {} variables, {} restricciones, {pairs} pares de operaciones; {}",
        sol.solver,
        sol.cols,
        sol.rows,
        if ok { "óptimo probado".to_string() } else { format!("se detuvo a los {} s con brecha {}", fmt(limit), sol.gap.map(|g| format!("{} %", fmt(tidy(100.0 * g)))).unwrap_or("desconocida".into())) }
    );
    Ok((s, ok, how))
}

// ---------------------------------------------------------------- cuello de botella móvil

/// 1 | r_j, q_j | máx(C_j + q_j): ramificación y acotamiento con la cota del
/// programa con interrupciones (Jackson). Devuelve (valor, secuencia).
fn one_machine_rq(r: &[f64], p: &[f64], q: &[f64], t0: f64) -> (f64, Vec<usize>) {
    let n = r.len();
    // Schrage (sin interrupciones) como solución inicial
    let schrage = || {
        let mut done = vec![false; n];
        let mut t = t0;
        let mut seq = vec![];
        let mut val = f64::NEG_INFINITY;
        for _ in 0..n {
            let minr = (0..n).filter(|&j| !done[j]).map(|j| r[j]).fold(f64::INFINITY, f64::min);
            t = t.max(minr);
            let j = (0..n).filter(|&j| !done[j] && r[j] <= t + 1e-9).max_by(|&a, &b| q[a].partial_cmp(&q[b]).unwrap().then(b.cmp(&a))).unwrap();
            t += p[j];
            val = val.max(t + q[j]);
            done[j] = true;
            seq.push(j);
        }
        (val, seq)
    };
    let preemptive = |done: &[bool], t0: f64| -> f64 {
        let mut rem: Vec<f64> = (0..n).map(|j| if done[j] { 0.0 } else { p[j] }).collect();
        let mut t = t0;
        let mut val = f64::NEG_INFINITY;
        loop {
            let pend: Vec<usize> = (0..n).filter(|&j| rem[j] > 1e-12).collect();
            if pend.is_empty() {
                return val;
            }
            let minr = pend.iter().map(|&j| r[j]).fold(f64::INFINITY, f64::min);
            t = t.max(minr);
            let j = *pend.iter().filter(|&&j| r[j] <= t + 1e-9).max_by(|&&a, &&b| q[a].partial_cmp(&q[b]).unwrap()).unwrap();
            // corre hasta que termine o llegue otro con más cola
            let next_r = pend.iter().filter(|&&k| r[k] > t + 1e-9 && q[k] > q[j]).map(|&k| r[k]).fold(f64::INFINITY, f64::min);
            let run = rem[j].min(next_r - t);
            t += run;
            rem[j] -= run;
            if rem[j] <= 1e-12 {
                val = val.max(t + q[j]);
            }
        }
    };
    let (mut best, mut best_seq) = schrage();
    let mut nodes = 0u64;
    fn go(
        seq: &mut Vec<usize>,
        done: &mut Vec<bool>,
        t: f64,
        cur: f64,
        r: &[f64],
        p: &[f64],
        q: &[f64],
        best: &mut f64,
        best_seq: &mut Vec<usize>,
        nodes: &mut u64,
        pre: &dyn Fn(&[bool], f64) -> f64,
    ) {
        let n = r.len();
        if seq.len() == n {
            if cur < *best - 1e-9 {
                *best = cur;
                *best_seq = seq.clone();
            }
            return;
        }
        *nodes += 1;
        if *nodes > 300_000 {
            return;
        }
        let lb = cur.max(pre(done, t));
        if lb >= *best - 1e-9 {
            return;
        }
        // solo programas activos: el siguiente empieza antes de que pueda terminar cualquier otro
        let horizon = (0..n).filter(|&j| !done[j]).map(|j| t.max(r[j]) + p[j]).fold(f64::INFINITY, f64::min);
        let mut cands: Vec<usize> = (0..n).filter(|&j| !done[j] && r[j] < horizon - 1e-12).collect();
        cands.sort_by(|&a, &b| q[b].partial_cmp(&q[a]).unwrap());
        for j in cands {
            let st = t.max(r[j]);
            let en = st + p[j];
            done[j] = true;
            seq.push(j);
            go(seq, done, en, cur.max(en + q[j]), r, p, q, best, best_seq, nodes, pre);
            seq.pop();
            done[j] = false;
        }
    }
    let mut seq = vec![];
    let mut done = vec![false; n];
    go(&mut seq, &mut done, t0, f64::NEG_INFINITY, r, p, q, &mut best, &mut best_seq, &mut nodes, &preemptive);
    (best, best_seq)
}

struct SbOut {
    sched: Sched,
    rows: Vec<Vec<String>>,
}

/// Cuello de botella móvil (Adams, Balas y Zawack) para Cmax en un taller clásico.
fn shifting_bottleneck(d: &Data) -> Result<SbOut, ModError> {
    if !d.classic() {
        return invalid("el cuello de botella móvil es para el taller con una máquina por centro de trabajo");
    }
    let n = d.n();
    let nm = d.inst.len();
    // nodos = operaciones
    let mut id = vec![];
    let mut nodes: Vec<(usize, usize, usize, f64)> = vec![]; // (trabajo, k, máquina, p)
    for j in 0..n {
        let mut v = vec![];
        for (k, op) in d.ops[j].iter().enumerate() {
            v.push(nodes.len());
            nodes.push((j, k, op.alts[0].0, op.alts[0].1));
        }
        id.push(v);
    }
    let nn = nodes.len();
    let on_m: Vec<Vec<usize>> = (0..nm).map(|i| (0..nn).filter(|&o| nodes[o].2 == i).collect()).collect();
    // cabezas y colas con las secuencias fijadas
    let heads_tails = |fixed: &Vec<Option<Vec<usize>>>| -> Option<(Vec<f64>, Vec<f64>, f64)> {
        let mut succ: Vec<Vec<usize>> = vec![vec![]; nn];
        for j in 0..n {
            for k in 1..id[j].len() {
                succ[id[j][k - 1]].push(id[j][k]);
            }
        }
        for s in fixed.iter().flatten() {
            for w in s.windows(2) {
                succ[w[0]].push(w[1]);
            }
        }
        let mut indeg = vec![0usize; nn];
        for v in &succ {
            for &x in v {
                indeg[x] += 1;
            }
        }
        let mut order = vec![];
        let mut stack: Vec<usize> = (0..nn).filter(|&x| indeg[x] == 0).collect();
        while let Some(x) = stack.pop() {
            order.push(x);
            for &y in &succ[x] {
                indeg[y] -= 1;
                if indeg[y] == 0 {
                    stack.push(y);
                }
            }
        }
        if order.len() < nn {
            return None;
        }
        let mut r: Vec<f64> = (0..nn)
            .map(|o| {
                let base = if nodes[o].1 == 0 { d.ready[nodes[o].0] } else { 0.0 };
                base.max(d.iready[nodes[o].2])
            })
            .collect();
        for &x in &order {
            for &y in &succ[x] {
                r[y] = r[y].max(r[x] + nodes[x].3);
            }
        }
        let mut q = vec![0.0; nn];
        for &x in order.iter().rev() {
            for &y in &succ[x] {
                q[x] = f64::max(q[x], nodes[y].3 + q[y]);
            }
        }
        let cmax = (0..nn).map(|o| r[o] + nodes[o].3 + q[o]).fold(0.0, f64::max);
        Some((r, q, cmax))
    };
    let solve_m = |i: usize, r: &[f64], q: &[f64]| -> (f64, Vec<usize>) {
        let ops = &on_m[i];
        let (v, s) = one_machine_rq(&ops.iter().map(|&o| r[o]).collect::<Vec<_>>(), &ops.iter().map(|&o| nodes[o].3).collect::<Vec<_>>(), &ops.iter().map(|&o| q[o]).collect::<Vec<_>>(), d.iready[i]);
        (v, s.into_iter().map(|x| ops[x]).collect())
    };
    let mut fixed: Vec<Option<Vec<usize>>> = vec![None; nm];
    for i in 0..nm {
        if on_m[i].len() <= 1 {
            fixed[i] = Some(on_m[i].clone());
        }
    }
    let mut rows = vec![];
    let mut it = 0;
    while fixed.iter().any(|f| f.is_none()) {
        it += 1;
        let (r, q, cmax) = heads_tails(&fixed).ok_or_else(|| ModError::Invalid("el grafo quedó con un ciclo".into()))?;
        let mut best: Option<(f64, usize, Vec<usize>)> = None;
        let mut vals = vec![];
        for i in 0..nm {
            if fixed[i].is_some() {
                continue;
            }
            let (v, s) = solve_m(i, &r, &q);
            vals.push(format!("{} = {}", d.inst[i], fmt(tidy(v))));
            if best.as_ref().map(|b| v > b.0 + 1e-9).unwrap_or(true) {
                best = Some((v, i, s));
            }
        }
        let (v, i, s) = best.unwrap();
        let mut seqtxt = s.iter().map(|&o| d.names[nodes[o].0].clone()).collect::<Vec<_>>().join(" → ");
        fixed[i] = Some(s);
        // reoptimización de las máquinas ya fijadas
        for i2 in 0..nm {
            if i2 == i || on_m[i2].len() <= 1 || fixed[i2].is_none() {
                continue;
            }
            let keep = fixed[i2].take();
            match heads_tails(&fixed) {
                Some((r2, q2, _)) => {
                    let (_, s2) = solve_m(i2, &r2, &q2);
                    fixed[i2] = Some(s2);
                    if heads_tails(&fixed).is_none() {
                        fixed[i2] = keep;
                    }
                }
                None => fixed[i2] = keep,
            }
        }
        if heads_tails(&fixed).is_none() {
            // ordenar por cabezas evita ciclos (respeta las rutas)
            let mut s = fixed[i].take().unwrap();
            s.sort_by(|&a, &b| r[a].partial_cmp(&r[b]).unwrap());
            seqtxt = s.iter().map(|&o| d.names[nodes[o].0].clone()).collect::<Vec<_>>().join(" → ");
            fixed[i] = Some(s);
        }
        rows.push(vec![it.to_string(), fmt(tidy(cmax)), vals.join("; "), d.inst[i].clone(), fmt(tidy(v)), seqtxt]);
    }
    let (r, _, _) = heads_tails(&fixed).ok_or_else(|| ModError::Invalid("el grafo quedó con un ciclo".into()))?;
    let mut s = Sched { ops: vec![vec![]; n], ..Default::default() };
    for o in 0..nn {
        let (j, _, i, p) = nodes[o];
        s.ops[j].push((i, r[o], r[o] + p));
    }
    Ok(SbOut { sched: s, rows })
}

// ---------------------------------------------------------------- construir los datos

fn instances(machines: &[Machine]) -> (Vec<String>, Vec<usize>, Vec<Vec<usize>>) {
    let mut inst = vec![];
    let mut wc = vec![];
    let mut of = vec![];
    for (k, mc) in machines.iter().enumerate() {
        let c = mc.count.max(1);
        let mut v = vec![];
        for q in 0..c {
            v.push(inst.len());
            inst.push(if c == 1 { mc.name.clone() } else { format!("{}.{}", mc.name, q + 1) });
            wc.push(k);
        }
        of.push(v);
    }
    (inst, wc, of)
}

fn build(m: &JobModel, cyclic: bool) -> Result<Data, ModError> {
    let n = m.jobs.len();
    if n == 0 {
        return invalid("hacen falta trabajos");
    }
    check_names("trabajos", &m.jobs.iter().map(|x| &x.name).collect::<Vec<_>>())?;
    let machines: Vec<Machine> = if m.problem_type == JobType::SingleMachine {
        vec![m.machines.first().cloned().map(|mut x| {
            x.count = 1;
            x
        }).unwrap_or(Machine { name: "Máquina".into(), count: 1, ready: 0.0, idle_cost: 0.0, busy_cost: 0.0 })]
    } else {
        m.machines.clone()
    };
    if machines.is_empty() {
        return invalid("hacen falta máquinas");
    }
    check_names("máquinas", &machines.iter().map(|x| &x.name).collect::<Vec<_>>())?;
    if machines.iter().map(|x| x.count).sum::<u32>() > 500 {
        return invalid("demasiadas máquinas (más de 500)");
    }
    let (inst, inst_wc, of) = instances(&machines);
    let nm = machines.len();
    let wcnames: Vec<String> = machines.iter().map(|x| x.name.clone()).collect();
    let time = |j: usize, k: usize| m.times.get(j).and_then(|r| r.get(k)).copied().flatten();
    let neg = |name: &str| ModError::Invalid(format!("{name}: los tiempos no pueden ser negativos"));
    let mut ops = vec![];
    for (j, job) in m.jobs.iter().enumerate() {
        let mut v = vec![];
        match m.problem_type {
            JobType::FlowShop => {
                for k in 0..nm {
                    let p = time(j, k).unwrap_or(0.0);
                    if p < 0.0 {
                        return Err(neg(&job.name));
                    }
                    v.push(Op { wc: k, alts: of[k].iter().map(|&i| (i, p)).collect() });
                }
            }
            JobType::SingleMachine => {
                let p = job.process.or_else(|| time(j, 0)).ok_or_else(|| ModError::Invalid(format!("{}: falta el tiempo de proceso", job.name)))?;
                if p < 0.0 {
                    return Err(neg(&job.name));
                }
                v.push(Op { wc: 0, alts: vec![(0, p)] });
            }
            JobType::ParallelMachines => {
                let mut alts = vec![];
                for k in 0..nm {
                    if let Some(p) = time(j, k) {
                        if p < 0.0 {
                            return Err(neg(&job.name));
                        }
                        alts.extend(of[k].iter().map(|&i| (i, p)));
                    }
                }
                if alts.is_empty() {
                    // un solo tiempo en "process" sirve para máquinas idénticas
                    match job.process {
                        Some(p) if p >= 0.0 => alts = (0..inst.len()).map(|i| (i, p)).collect(),
                        _ => return invalid(format!("{}: no tiene tiempo en ninguna máquina", job.name)),
                    }
                }
                v.push(Op { wc: 0, alts });
            }
            JobType::JobShop => {
                for part in job.operations.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()) {
                    let part = part.trim_matches('"');
                    let (a, b) = part.split_once('/').ok_or_else(|| ModError::Invalid(format!("{}: «{part}» debe tener la forma tiempo/máquina (p. ej. 12.5/3)", job.name)))?;
                    let p = parse_num(a).ok_or_else(|| ModError::Invalid(format!("{}: «{a}» no es un tiempo", job.name)))?;
                    if p < 0.0 {
                        return Err(neg(&job.name));
                    }
                    let b = b.trim();
                    let k = wcnames
                        .iter()
                        .position(|x| x.eq_ignore_ascii_case(b))
                        .or_else(|| b.parse::<usize>().ok().filter(|k| *k >= 1 && *k <= nm).map(|k| k - 1))
                        .ok_or_else(|| ModError::Invalid(format!("{}: la máquina «{b}» no existe", job.name)))?;
                    v.push(Op { wc: k, alts: of[k].iter().map(|&i| (i, p)).collect() });
                }
                if v.is_empty() {
                    return invalid(format!("{}: no tiene operaciones", job.name));
                }
            }
        }
        ops.push(v);
    }
    let setup = if m.problem_type == JobType::SingleMachine && m.setups.iter().flatten().any(|x| x.map(|v| v != 0.0).unwrap_or(false)) {
        let mut s = vec![vec![0.0; n]; n];
        for a in 0..n {
            for b in 0..n {
                if a != b {
                    let v = m.setups.get(a).and_then(|r| r.get(b)).copied().flatten().unwrap_or(0.0);
                    if v < 0.0 {
                        return invalid("los tiempos de montaje no pueden ser negativos");
                    }
                    s[a][b] = v;
                }
            }
        }
        Some(s)
    } else {
        None
    };
    Ok(Data {
        kind: m.problem_type,
        names: m.jobs.iter().map(|x| x.name.clone()).collect(),
        wcnames,
        inst_wc,
        iready: (0..inst.len()).map(|i| machines[i_wc(&of, i)].ready).collect(),
        icost: (0..inst.len()).map(|i| [machines[i_wc(&of, i)].idle_cost, machines[i_wc(&of, i)].busy_cost]).collect(),
        inst,
        ops,
        ready: m.jobs.iter().map(|x| x.ready).collect(),
        due: m.jobs.iter().map(|x| x.due).collect(),
        weight: m.jobs.iter().map(|x| x.weight).collect(),
        prio: m.jobs.iter().map(|x| x.priority).collect(),
        arrival: m.jobs.iter().map(|x| x.arrival.unwrap_or(x.ready)).collect(),
        rem_ops: m.jobs.iter().map(|x| x.remaining_ops).collect(),
        jcost: m.jobs.iter().map(|x| [x.idle_cost, x.busy_cost, x.late_cost, x.early_cost]).collect(),
        setup,
        cyclic,
    })
}

fn i_wc(of: &[Vec<usize>], i: usize) -> usize {
    of.iter().position(|v| v.contains(&i)).unwrap_or(0)
}

fn gantt(d: &Data, s: &Sched, by_machine: bool, unit: &str) -> Block {
    let tones = [Tone::Accent, Tone::Highlight, Tone::Good, Tone::Normal, Tone::Bad];
    let rows: Vec<GanttRow> = if by_machine {
        (0..d.inst.len())
            .map(|k| {
                let mut bars: Vec<GanttBar> = vec![];
                for j in 0..d.n() {
                    for o in &s.ops[j] {
                        if o.0 == k && o.2 > o.1 {
                            bars.push(GanttBar { start: o.1, end: o.2, label: Some(d.names[j].clone()), tone: tones[j % tones.len()] });
                        }
                    }
                }
                for st in &s.setups {
                    if st.0 == k && st.2 > st.1 {
                        bars.push(GanttBar { start: st.1, end: st.2, label: Some(format!("montaje → {}", d.names[st.3])), tone: Tone::Muted });
                    }
                }
                bars.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap());
                GanttRow { label: d.inst[k].clone(), bars }
            })
            .collect()
    } else {
        (0..d.n())
            .map(|j| GanttRow {
                label: d.names[j].clone(),
                bars: s.ops[j].iter().filter(|o| o.2 > o.1).map(|o| GanttBar { start: o.1, end: o.2, label: Some(d.inst[o.0].clone()), tone: tones[o.0 % tones.len()] }).collect(),
            })
            .collect()
    };
    Block::Gantt(Gantt { title: Some(if by_machine { "Gantt por máquina".into() } else { "Gantt por trabajo".into() }), unit: unit.into(), rows, markers: vec![], legend: vec![] })
}

pub struct JobMod;

impl TypedModule for JobMod {
    type Model = JobModel;
    type Options = JobOptions;

    fn file_tag(&self) -> &'static str {
        "SCH"
    }

    /// WinQSB (SCH…), LEKIN (archivo .job, que empieza con «Shop:») y el formato
    /// propio de Nativo para lo que WinQSB no guarda (IAQSB-JOB y el modelo en JSON).
    fn file_tags(&self) -> Vec<&'static str> {
        vec!["SCH", "SHOP:", "IAQSB-JOB"]
    }

    fn spec(&self) -> ModuleSpec {
        let costs = || {
            vec![
                Field::number("priority", "Índice de prioridad"),
                Field::number("idle_cost", "Costo esperando"),
                Field::number("busy_cost", "Costo en proceso"),
                Field::number("late_cost", "Costo por retraso"),
                Field::number("early_cost", "Costo por adelanto"),
            ]
        };
        let job_cols = |shop: bool| {
            let mut v = vec![Field::text("name", "Trabajo")];
            if shop {
                v.push(Field::list("operations", "Operaciones (tiempo/máquina)").help("En orden, p. ej. 12/1, 5/3 o 12/Torno"));
            }
            v.extend([Field::number("ready", "Disponible desde"), Field::number("due", "Fecha de entrega").optional(), Field::number("weight", "Peso").default(1.0)]);
            v.extend(costs());
            v
        };
        let single_cols = {
            let mut v = vec![
                Field::text("name", "Trabajo"),
                Field::number("process", "Tiempo de proceso"),
                Field::number("ready", "Disponible desde"),
                Field::number("due", "Fecha de entrega").optional(),
                Field::number("weight", "Peso").default(1.0),
                Field::number("arrival", "Fecha del pedido").optional().help("Orden de llegada para FCFS; vacío = la de disponible"),
                Field::number("remaining_ops", "Operaciones restantes").optional().help("Para S/RO (holgura por operación restante); vacío = 1"),
            ];
            v.extend(costs());
            v
        };
        let count = Field::integer("count", "Máquinas iguales", 1).help("Varias máquinas iguales en el centro de trabajo: taller o flujo flexible");
        let mach_cols = vec![Field::text("name", "Máquina"), count.clone(), Field::number("ready", "Disponible desde"), Field::number("idle_cost", "Costo ociosa"), Field::number("busy_cost", "Costo ocupada")];
        let mut jobs_axis = Axis::new("jobs", "Trabajo").add("Añadir trabajo");
        for f in job_cols(false).into_iter().skip(1) {
            jobs_axis = jobs_axis.extra(f);
        }
        let mut mach_axis = Axis::new("machines", "Máquina").add("Añadir máquina");
        for f in mach_cols.clone().into_iter().skip(1) {
            mach_axis = mach_axis.extra(f);
        }
        let crit: Vec<(&str, &str)> = CRITERIA.iter().map(|c| (c.1, c.2)).collect();
        let rules: Vec<(&str, &str)> = Rule::ALL.iter().map(|r| (r.id(), r.label())).collect();
        let flows = [
            ("cds", FlowMethod::Cds),
            ("johnson", FlowMethod::Johnson),
            ("palmer", FlowMethod::Palmer),
            ("gupta", FlowMethod::Gupta),
            ("dannenbring", FlowMethod::Dannenbring),
            ("hundal_rajgopal", FlowMethod::HundalRajgopal),
            ("ho_chang", FlowMethod::HoChang),
            ("neh", FlowMethod::Neh),
            ("all_heuristics", FlowMethod::AllHeuristics),
            ("random", FlowMethod::Random),
            ("enumeration", FlowMethod::Enumeration),
        ];
        let flow_opts: Vec<(&str, &str)> = flows.iter().map(|(id, f)| (*id, f.label())).collect();
        let unit = || Widget::params(None, vec![Field::text("time_unit", "Unidad de tiempo")]);
        let rule_types = ["job_shop", "single_machine", "parallel_machines"];
        ModuleSpec {
            id: "job".into(),
            winqsb: "JOB".into(),
            name: "Programación de trabajos".into(),
            description: "Una máquina (con montajes), máquinas paralelas, flujo y taller (también flexibles): 17 reglas, Johnson, CDS, NEH, cuello de botella móvil y óptimos exactos; 23 medidas".into(),
            file_ext: "JOB".into(),
            problem_types: vec![
                ProblemType {
                    id: "single_machine".into(),
                    label: "Una máquina".into(),
                    description: "Secuenciar trabajos en una máquina, con o sin montajes que dependen de la secuencia".into(),
                    dims: vec![Field::integer("jobs", "Número de trabajos", 5)],
                    layout: vec![
                        unit(),
                        Widget::records(Some("Trabajos"), "jobs", single_cols, Some("Añadir trabajo")),
                        Widget::matrix(
                            Some("Tiempos de montaje según la secuencia (opcional)"),
                            "setups",
                            Axis::new("jobs", "Anterior"),
                            Axis::new("jobs", "Siguiente"),
                            Field::number("s", "Montaje").optional().help("Una celda vacía significa que no hay montaje (0)."),
                        ),
                    ],
                },
                ProblemType {
                    id: "parallel_machines".into(),
                    label: "Máquinas paralelas".into(),
                    description: "Cada trabajo se hace en una de varias máquinas (idénticas o con tiempos distintos)".into(),
                    dims: vec![Field::integer("jobs", "Número de trabajos", 6), Field::integer("machines", "Número de máquinas", 2)],
                    layout: vec![unit(), Widget::matrix(Some("Tiempos de proceso (trabajo × máquina; vacío = no se puede)"), "times", jobs_axis.clone(), mach_axis.clone(), Field::number("p", "Tiempo").optional().help("Una celda vacía significa que el trabajo no se puede hacer en esa máquina."))],
                },
                ProblemType {
                    id: "flow_shop".into(),
                    label: "Flujo (flow shop)".into(),
                    description: "Todos los trabajos pasan por las máquinas en el mismo orden (con varias máquinas iguales: flujo flexible)".into(),
                    dims: vec![Field::integer("jobs", "Número de trabajos", 5), Field::integer("machines", "Número de máquinas", 3)],
                    layout: vec![unit(), Widget::matrix(Some("Tiempos de proceso (trabajo × máquina)"), "times", jobs_axis, mach_axis, Field::number("p", "Tiempo"))],
                },
                ProblemType {
                    id: "job_shop".into(),
                    label: "Taller (job shop)".into(),
                    description: "Cada trabajo tiene su propia ruta de máquinas (con varias máquinas iguales: taller flexible)".into(),
                    dims: vec![Field::integer("jobs", "Número de trabajos", 4), Field::integer("machines", "Número de máquinas", 3)],
                    layout: vec![unit(), Widget::records(Some("Trabajos"), "jobs", job_cols(true), Some("Añadir trabajo")), Widget::records(Some("Máquinas"), "machines", mach_cols, Some("Añadir máquina"))],
                },
            ],
            options: vec![
                Field::boolean("steps", "Mostrar paso a paso", true),
                Field::choice("criterion", "Criterio", &crit).default("cmax"),
                Field::choice(
                    "shop_method",
                    "Método",
                    &[("rule", "Regla de despacho"), ("all_rules", "Todas las reglas"), ("random", "Generación aleatoria"), ("shifting_bottleneck", "Cuello de botella móvil (Cmax)"), ("optimal", "Óptimo (programación entera)")],
                )
                .comparable()
                .default("rule")
                .show_if("problem_type", &["job_shop"]),
                Field::choice("machine_method", "Método", &[("rule", "Regla de prioridad"), ("all_rules", "Todas las reglas"), ("random", "Generación aleatoria"), ("optimal", "Óptimo exacto")])
                    .comparable()
                    .default("rule")
                    .show_if("problem_type", &["single_machine", "parallel_machines"]),
                Field::choice("rule", "Regla principal", &rules).comparable().default("spt").show_if("problem_type", &rule_types),
                Field::choice("tie_breaker", "Desempate", &rules).default("fcfs").show_if("problem_type", &rule_types),
                Field::choice("priorities", "Prioridades", &[("dynamic", "Dinámicas (se recalculan cada vez que una máquina queda libre)"), ("static", "Estáticas (se calculan una vez, al inicio)")])
                    .default("dynamic")
                    .show_if("problem_type", &rule_types),
                Field::number("atc_k", "K de la regla ATC").default(2.0).show_if("rule", &["atc"]),
                Field::choice(
                    "assign",
                    "Asignación a las máquinas",
                    &[("first_available", "Primera máquina disponible"), ("fastest", "Mínimo tiempo de procesamiento"), ("earliest_finish", "La máquina donde termina antes (lista)")],
                )
                .comparable()
                .default("first_available")
                .show_if("problem_type", &["parallel_machines"]),
                Field::choice("flow_method", "Método", &flow_opts).comparable().default("cds").show_if("problem_type", &["flow_shop"]),
                Field::boolean("cyclic", "Programación cíclica (al final se vuelve a montar el primer trabajo)", false).show_if("problem_type", &["single_machine"]),
                Field::number("time_limit", "Tiempo máximo del óptimo (segundos)").default(30.0),
                Field::text("sequence", "Secuencia propia (opcional)")
                    .optional()
                    .help("Para evaluar una secuencia: los trabajos en orden, separados por comas (p. ej. A, D, C, B)")
                    .show_if("problem_type", &["single_machine", "flow_shop"]),
                Field::integer("schedules", "Programas aleatorios", 1000),
                Field::integer("seed", "Semilla", 27437),
            ],
        }
    }

    fn template(&self, pt: &str, dims: &Value) -> Result<JobModel, ModError> {
        let t: JobType = serde_json::from_value(Value::from(pt)).map_err(|_| ModError::Invalid(format!("tipo de problema desconocido: {pt}")))?;
        let n = dim(dims, "jobs", 4, 1, 500)?;
        let nm = if t == JobType::SingleMachine { 1 } else { dim(dims, "machines", 3, 1, 100)? };
        let jobs = (1..=n)
            .map(|i| {
                serde_json::from_value(json!({
                    "name": format!("Trabajo{i}"),
                    "operations": if t == JobType::JobShop { (1..=nm).map(|k| format!("1/{k}")).collect::<Vec<_>>().join(", ") } else { String::new() },
                    "process": if t == JobType::SingleMachine { Some(1.0) } else { None },
                }))
                .unwrap()
            })
            .collect();
        let machines = (1..=nm).map(|k| serde_json::from_value(json!({"name": if t == JobType::SingleMachine { "Máquina".to_string() } else { format!("Máquina{k}") }})).unwrap()).collect();
        let times = if matches!(t, JobType::FlowShop | JobType::ParallelMachines) { vec![vec![Some(1.0); nm]; n] } else { vec![] };
        Ok(JobModel { name: "Programación nueva".into(), problem_type: t, time_unit: "minuto".into(), jobs, machines, times, setups: vec![] })
    }

    fn solve(&self, m: &JobModel, o: &JobOptions) -> Result<Report, ModError> {
        solve(m, o)
    }

    fn read(&self, bytes: &[u8]) -> Result<JobModel, ModError> {
        let txt = String::from_utf8_lossy(bytes);
        let t = txt.trim_start_matches('\u{feff}');
        if t.trim_start().to_ascii_uppercase().starts_with("IAQSB-JOB") {
            let rest = t.split_once('\n').map(|x| x.1).unwrap_or("");
            return serde_json::from_str(rest).map_err(|e| ModError::Format(e.to_string()));
        }
        if txt.contains("Job:") && txt.contains("Oper:") {
            return read_lekin(&txt);
        }
        read_job(bytes)
    }

    fn write(&self, m: &JobModel) -> Result<Vec<u8>, ModError> {
        // WinQSB no tiene máquinas paralelas, una máquina con montajes ni centros con varias máquinas
        let propio = matches!(m.problem_type, JobType::ParallelMachines | JobType::SingleMachine) || m.machines.iter().any(|x| x.count > 1);
        if propio {
            return Ok(format!("IAQSB-JOB\n{}", serde_json::to_string_pretty(m).unwrap()).into_bytes());
        }
        Ok(write_job(m))
    }

    fn examples(&self) -> Vec<(&'static str, JobModel)> {
        let ex = |s: &str| serde_json::from_str::<JobModel>(s).unwrap();
        vec![
            ("una_maquina_tardanza", ex(include_str!("ejemplos/una_maquina.json"))),
            ("montajes_cinco_pedidos", ex(include_str!("ejemplos/montajes.json"))),
            ("paralelas_tres_maquinas", ex(include_str!("ejemplos/paralelas.json"))),
            ("taller_cuatro_trabajos", ex(include_str!("ejemplos/taller.json"))),
            ("taller_flexible", ex(include_str!("ejemplos/taller_flexible.json"))),
            ("flujo_johnson", ex(include_str!("ejemplos/johnson.json"))),
            ("flujo_cinco_maquinas", ex(include_str!("ejemplos/flujo.json"))),
            ("flujo_cuatro_maquinas", ex(include_str!("ejemplos/flujo_cds.json"))),
        ]
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn solve(m: &JobModel, o: &JobOptions) -> Result<Report, ModError> {
    let d = build(m, o.cyclic && m.problem_type == JobType::SingleMachine)?;
    let n = d.n();
    let u = &m.time_unit;
    let crit_i = crit_index(o.criterion);
    let mut rng = rand_chacha::ChaCha8Rng::seed_from_u64(o.seed);
    let mut trace: Vec<Vec<String>> = vec![];
    let mut comparison: Vec<(String, Measures)> = vec![];
    let mut steps_v = vec![];
    let mut proven = false;
    let disp = |rule: Rule| DispOpts { rule, tie: o.tie_breaker, stat: o.priorities == Priorities::Static, k: o.atc_k, assign: o.assign };
    let compare_rules = |comparison: &mut Vec<(String, Measures)>| -> Vec<(Rule, Sched, f64)> {
        let mut out = vec![];
        for r in Rule::ALL {
            if r == Rule::Sst && d.setup.is_none() {
                continue;
            }
            let mut tmp = vec![];
            let mut rr = rand_chacha::ChaCha8Rng::seed_from_u64(o.seed);
            let s = rule_sched(&d, disp(r), &mut rr, &mut tmp, 0);
            let ms = measures(&d, &s);
            let sc = score(&ms, o.criterion);
            comparison.push((r.label().to_string(), ms));
            out.push((r, s, sc));
        }
        out
    };
    let random_best = |rng: &mut rand_chacha::ChaCha8Rng| {
        let k = o.schedules.clamp(1, 1_000_000);
        let mut best: Option<(f64, Sched)> = None;
        for _ in 0..k {
            let mut tmp = vec![];
            let s = rule_sched(&d, DispOpts { rule: Rule::Random, tie: Rule::Random, ..disp(Rule::Random) }, rng, &mut tmp, 0);
            let sc = score(&measures(&d, &s), o.criterion);
            if best.as_ref().map(|b| sc < b.0 - 1e-12).unwrap_or(true) {
                best = Some((sc, s));
            }
        }
        (best.unwrap().1, format!("el mejor de {k} programas aleatorios"))
    };
    let trace_n = 40;
    // secuencia dada (para revisar una respuesta o la que encontró otro programa)
    let fixed: Option<Vec<usize>> = if o.sequence.trim().is_empty() {
        None
    } else {
        if !matches!(m.problem_type, JobType::SingleMachine | JobType::FlowShop) {
            return invalid("la secuencia propia es para una máquina y el flujo");
        }
        let mut ord = vec![];
        for part in o.sequence.split([',', ';', '→', '>', '-']).map(str::trim).filter(|x| !x.is_empty()) {
            let j = d.names.iter().position(|x| x.eq_ignore_ascii_case(part)).ok_or_else(|| ModError::Invalid(format!("la secuencia nombra «{part}», que no es un trabajo")))?;
            if ord.contains(&j) {
                return invalid(format!("la secuencia repite «{part}»"));
            }
            ord.push(j);
        }
        if ord.len() != n {
            return invalid(format!("la secuencia debe tener los {n} trabajos"));
        }
        Some(ord)
    };
    let (sched, method_txt) = if let Some(ord) = &fixed {
        (seq_sched(&d, ord), "secuencia dada".to_string())
    } else {
        match m.problem_type {
        JobType::JobShop | JobType::SingleMachine | JobType::ParallelMachines => {
            let method = if m.problem_type == JobType::JobShop {
                o.shop_method
            } else {
                match o.machine_method {
                    MachineMethod::Rule => ShopMethod::Rule,
                    MachineMethod::AllRules => ShopMethod::AllRules,
                    MachineMethod::Random => ShopMethod::Random,
                    MachineMethod::Optimal => ShopMethod::Optimal,
                }
            };
            let rows = compare_rules(&mut comparison);
            // una máquina: el óptimo también se compara (si es rápido)
            if m.problem_type == JobType::SingleMachine && method != ShopMethod::Optimal && n <= 12 && crit_kind(o.criterion) != CritKind::Other {
                let starts: Vec<Vec<usize>> = rows.iter().map(|r| order_of(&r.1)).collect();
                if let Ok((seq, true, _)) = seq_optimum(&d, o.criterion, 2.0, &starts) {
                    comparison.push((format!("Óptimo ({})", seq.iter().map(|&j| d.names[j].as_str()).collect::<Vec<_>>().join("-")), measures(&d, &seq_sched(&d, &seq))));
                }
            }
            match method {
                ShopMethod::Rule => {
                    let s = rule_sched(&d, disp(o.rule), &mut rng, &mut trace, trace_n);
                    let asig = match o.assign {
                        Assign::FirstAvailable => "primera máquina disponible",
                        Assign::Fastest => "mínimo tiempo de procesamiento",
                        Assign::EarliestFinish => "cada trabajo a la máquina donde termina antes",
                    };
                    let txt = match (o.tie_breaker != o.rule, m.problem_type == JobType::ParallelMachines) {
                        (true, true) => format!("regla {} con desempate {}; asignación: {}", o.rule.label(), o.tie_breaker.label(), asig),
                        (true, false) => format!("regla {} con desempate {}", o.rule.label(), o.tie_breaker.label()),
                        (false, true) => format!("regla {}; asignación: {}", o.rule.label(), asig),
                        (false, false) => format!("regla {}", o.rule.label()),
                    };
                    (s, txt)
                }
                ShopMethod::AllRules => {
                    let (r, s, _) = rows.into_iter().fold(None::<(Rule, Sched, f64)>, |b, x| match b {
                        Some(b) if b.2 <= x.2 + 1e-12 => Some(b),
                        _ => Some(x),
                    }).unwrap();
                    let mut rr = rand_chacha::ChaCha8Rng::seed_from_u64(o.seed);
                    rule_sched(&d, disp(r), &mut rr, &mut trace, trace_n);
                    (s, format!("la mejor de las reglas: {}", r.label()))
                }
                ShopMethod::Random => random_best(&mut rng),
                ShopMethod::ShiftingBottleneck => {
                    if o.criterion != Criterion::Cmax {
                        return invalid("el cuello de botella móvil minimiza Cmax: elige ese criterio o usa el óptimo");
                    }
                    let sb = shifting_bottleneck(&d)?;
                    if o.steps {
                        let mut t = Table::new(Some("Iteraciones del cuello de botella móvil"), &["Iteración", "Cmax del grafo", "Lmax de cada máquina libre", "Cuello de botella", "Lmax", "Secuencia fijada"]).left(2).left(3).left(5);
                        for r in &sb.rows {
                            t.row(r.iter().map(|x| Cell::from(x.as_str())).collect());
                        }
                        steps_v.push(step(
                            "Cuello de botella móvil",
                            "En cada iteración, con las secuencias ya fijadas se calcula para cada operación su cabeza (lo más temprano que puede empezar) y su cola (lo que falta después). Cada máquina sin secuencia se resuelve como un problema de una máquina 1|r_j|Lmax con esas cabezas y colas; la de mayor Lmax es el cuello de botella: se fija su secuencia y se reoptimizan las ya fijadas. El Cmax es la ruta más larga del grafo disyuntivo.",
                            vec![t.block()],
                        ));
                    }
                    (sb.sched, "cuello de botella móvil".to_string())
                }
                ShopMethod::Optimal => {
                    if m.problem_type == JobType::SingleMachine {
                        let starts: Vec<Vec<usize>> = rows.iter().map(|r| order_of(&r.1)).collect();
                        let (seq, ok, how) = seq_optimum(&d, o.criterion, o.time_limit, &starts)?;
                        proven = ok;
                        (seq_sched(&d, &seq), format!("{} por {how}", if ok { "óptimo" } else { "mejor programa encontrado" }))
                    } else {
                        let mut warm = rows.iter().min_by(|a, b| a.2.partial_cmp(&b.2).unwrap()).map(|r| r.1.clone());
                        if d.classic() && o.criterion == Criterion::Cmax && m.problem_type == JobType::JobShop {
                            if let Ok(sb) = shifting_bottleneck(&d) {
                                if warm.as_ref().map(|w| measures(&d, &sb.sched).v[0] < measures(&d, w).v[0]).unwrap_or(true) {
                                    warm = Some(sb.sched);
                                }
                            }
                        }
                        let (s, ok, how) = mip_optimum(&d, o.criterion, o.time_limit, warm.as_ref())?;
                        proven = ok;
                        (s, format!("{} por {how}", if ok { "óptimo" } else { "mejor programa encontrado" }))
                    }
                }
            }
        }
        JobType::FlowShop => {
            let eval = |ord: &[usize]| {
                let s = seq_sched(&d, ord);
                let ms = measures(&d, &s);
                (score(&ms, o.criterion), s, ms)
            };
            let mut starts = vec![];
            for h in FlowMethod::HEUR {
                let ord = flow_heuristic(&d, h);
                comparison.push((format!("{} ({})", h.label(), ord.iter().map(|&j| d.names[j].as_str()).collect::<Vec<_>>().join("-")), eval(&ord).2));
                starts.push(ord);
            }
            match o.flow_method {
                FlowMethod::AllHeuristics => {
                    let mut best: Option<(f64, Sched, FlowMethod)> = None;
                    for h in FlowMethod::HEUR {
                        let (sc, s, _) = eval(&flow_heuristic(&d, h));
                        if best.as_ref().map(|b| sc < b.0 - 1e-12).unwrap_or(true) {
                            best = Some((sc, s, h));
                        }
                    }
                    let (_, s, h) = best.unwrap();
                    (s, format!("la mejor heurística: {}", h.label()))
                }
                FlowMethod::Random => {
                    let k = o.schedules.clamp(1, 1_000_000);
                    let mut best: Option<(f64, Sched)> = None;
                    let mut ord: Vec<usize> = (0..n).collect();
                    for _ in 0..k {
                        for i in (1..n).rev() {
                            let j = rng.random_range(0..=i);
                            ord.swap(i, j);
                        }
                        let (sc, s, _) = eval(&ord);
                        if best.as_ref().map(|b| sc < b.0 - 1e-12).unwrap_or(true) {
                            best = Some((sc, s));
                        }
                    }
                    (best.unwrap().1, format!("la mejor de {k} secuencias aleatorias"))
                }
                FlowMethod::Enumeration => {
                    let (seq, ok, how) = seq_optimum(&d, o.criterion, o.time_limit, &starts)?;
                    proven = ok;
                    if o.steps {
                        steps_v.push(step(
                            "Ramificación y acotamiento",
                            "Se arma la secuencia trabajo por trabajo. Para una secuencia parcial se conoce el valor exacto de lo programado y, para cada trabajo que falta, una cota de su terminación (lo que le queda por hacer desde que se liberan las máquinas). Si la cota ya no mejora la mejor secuencia encontrada, la rama se descarta sin revisar sus permutaciones.",
                            vec![text(format!("Resultado: {how}."))],
                        ));
                    }
                    (seq_sched(&d, &seq), format!("{} por {how}", if ok { "óptimo de permutación" } else { "mejor permutación encontrada" }))
                }
                h => {
                    let ord = flow_heuristic(&d, h);
                    if o.steps {
                        steps_v.extend(flow_steps(&d, h, &ord));
                    }
                    (seq_sched(&d, &ord), h.label().to_string())
                }
            }
        }
        }
    };
    let ms = measures(&d, &sched);
    // tabla de desempeño
    let mut pt = Table::new(Some("Medidas de desempeño"), &["Medida", "Valor"]).left(0);
    for (i, c) in CRITERIA.iter().enumerate() {
        if c.0 == Criterion::Tst && d.setup.is_none() {
            continue;
        }
        let v = if c.0 == Criterion::Mu { 100.0 * ms.v[i] } else { ms.v[i] };
        let label = if c.0 == Criterion::Mu { "MU: utilización media de las máquinas (%)" } else { c.2.split(" (se").next().unwrap() };
        pt.row_tone(cells![label, tidy(v)], if i == crit_i { Tone::Highlight } else { Tone::Normal });
    }
    // programa por trabajo
    let mut jt = Table::new(Some("Programa de los trabajos"), &["Trabajo", "Operación", "Máquina", &format!("Inicio ({u})"), "Fin", "Fecha de entrega", "Retraso", "Tardanza"]).left(0).left(2);
    let order = order_of(&sched);
    for &j in &order {
        let cj = sched.ops[j].iter().map(|x| x.2).fold(d.ready[j], f64::max);
        for (k, op) in sched.ops[j].iter().enumerate() {
            let last = k + 1 == sched.ops[j].len();
            jt.row_tone(
                cells![
                    if k == 0 { d.names[j].clone() } else { String::new() },
                    k + 1,
                    &d.inst[op.0],
                    tidy(op.1),
                    tidy(op.2),
                    if last { d.due[j].map(tidy) } else { None },
                    if last { d.due[j].map(|dd| tidy(cj - dd)) } else { None },
                    if last { d.due[j].map(|dd| tidy((cj - dd).max(0.0))) } else { None }
                ],
                if last && d.due[j].map(|dd| cj > dd + 1e-9).unwrap_or(false) { Tone::Accent } else { Tone::Normal },
            );
        }
    }
    let cmp_title = if m.problem_type == JobType::FlowShop { "Comparación de las heurísticas" } else { "Comparación de las reglas" };
    let mut ct = Table::new(Some(cmp_title), &["Método", "Cmax", "MF", "ΣT", "Tmax", "NT", crit_code(o.criterion)]).left(0);
    let best_cmp = comparison.iter().map(|c| score(&c.1, o.criterion)).fold(f64::INFINITY, f64::min);
    for (name, mm) in &comparison {
        ct.row_tone(cells![name, tidy(mm.v[0]), tidy(mm.v[2]), tidy(mm.v[20]), tidy(mm.v[9]), mm.v[12], tidy(if o.criterion == Criterion::Mu { 100.0 * mm.v[crit_i] } else { mm.v[crit_i] })], if (score(mm, o.criterion) - best_cmp).abs() < 1e-9 { Tone::Highlight } else { Tone::Normal });
    }
    let mut st = vec![];
    if o.steps {
        if m.problem_type == JobType::SingleMachine {
            steps_v.insert(0, single_keys_step(&d, u));
        }
        if !trace.is_empty() {
            let mut tt = Table::new(Some("Decisiones de despacho"), &[&format!("Tiempo ({u})"), "Máquina", "Trabajos disponibles (valor de la regla)", "Elegido"]).left(1).left(2).left(3);
            for r in &trace {
                tt.row(r.iter().map(|x| Cell::from(x.as_str())).collect());
            }
            let desc = if o.priorities == Priorities::Static {
                "Cuando una máquina queda libre compiten los trabajos que ya llegaron; la regla elige el de menor valor (el desempate decide si empatan). Las prioridades se calcularon una vez, al inicio."
            } else {
                "Se busca la operación que puede empezar antes; en esa máquina compiten los trabajos ya disponibles y la regla elige el de menor valor, calculado en ese momento (el desempate decide si empatan). Se repite hasta programar todas las operaciones."
            };
            steps_v.push(step("Despacho", desc, vec![tt.block()]));
        }
        steps_v.push(step(
            "Medidas de desempeño",
            "Para cada trabajo: terminación C, flujo F = C − disponible, espera = F − proceso, retraso L = C − entrega, tardanza T = máx(L, 0) y adelanto = máx(−L, 0). Las medias se ponderan por el peso de cada trabajo; ΣT y ΣC son sumas simples.",
            vec![pt.clone().block()],
        ));
        if !comparison.is_empty() {
            steps_v.push(step("Comparar", "Con los mismos datos, cada método da un programa distinto: compara el criterio elegido.", vec![ct.clone().block()]));
        }
        st.push(steps(steps_v));
    }
    let main_v = tidy(if o.criterion == Criterion::Mu { 100.0 * ms.v[crit_i] } else { ms.v[crit_i] });
    let headline = format!("{}: {} = {} (Cmax = {} {u}).", capitalize(&method_txt), crit_code(o.criterion), fmt(main_v), fmt(tidy(ms.v[0])));
    let seq: Vec<&str> = order.iter().map(|&j| d.names[j].as_str()).collect();
    let mut sol = vec![metrics(vec![metric_main(crit_code(o.criterion), main_v), metric("Cmax", tidy(ms.v[0])), metric("Trabajos tardíos", ms.v[12])])];
    if matches!(m.problem_type, JobType::FlowShop | JobType::SingleMachine) {
        sol.push(text(format!("Secuencia: {}", seq.join(" → "))));
    }
    if m.problem_type == JobType::ParallelMachines || d.inst.len() > d.wcnames.len() {
        let mut lines = vec![];
        for i in 0..d.inst.len() {
            let mut v: Vec<(f64, usize)> = (0..n).flat_map(|j| sched.ops[j].iter().filter(|x| x.0 == i).map(move |x| (x.1, j))).collect();
            v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            if !v.is_empty() {
                lines.push(format!("{}: {}", d.inst[i], v.iter().map(|x| d.names[x.1].as_str()).collect::<Vec<_>>().join(" → ")));
            }
        }
        sol.push(text(lines.join("\n")));
    }
    if d.setup.is_some() {
        sol.push(text(format!("Tiempo total de montaje: {} {u}{}", fmt(tidy(ms.v[22])), if d.cyclic { " (incluye volver al primer trabajo)" } else { "" })));
    }
    sol.push(pt.block());
    sol.push(jt.block());
    let optimal = proven;
    Ok(Report::new("job", &m.name, if optimal { Status::Optimal } else { Status::Feasible }, headline)
        .section("solucion", "Solución", sol)
        .section("gantt", "Gantt", vec![gantt(&d, &sched, true, u), gantt(&d, &sched, false, u)])
        .section("comparacion", "Comparación", if comparison.is_empty() { vec![] } else { vec![ct.block()] })
        .section("pasos", "Paso a paso", st)
        .data(json!({
            "sequence": seq,
            "optimal": optimal,
            "measures": CRITERIA.iter().enumerate().map(|(i, c)| (c.1.to_string(), json!(tidy(ms.v[i])))).collect::<serde_json::Map<_, _>>(),
            "schedule": (0..n).map(|j| json!({"job": d.names[j], "operations": sched.ops[j].iter().map(|o| json!({"machine": d.inst[o.0], "start": tidy(o.1), "end": tidy(o.2)})).collect::<Vec<_>>()})).collect::<Vec<_>>(),
            "comparison": comparison.iter().map(|(name, mm)| json!({"method": name, "value": tidy(mm.v[crit_i]), "cmax": tidy(mm.v[0])})).collect::<Vec<_>>(),
        })))
}

/// Orden de los trabajos por el inicio de su primera operación.
fn order_of(s: &Sched) -> Vec<usize> {
    let n = s.ops.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| s.ops[a].first().map(|x| x.1).unwrap_or(0.0).partial_cmp(&s.ops[b].first().map(|x| x.1).unwrap_or(0.0)).unwrap().then(a.cmp(&b)));
    order
}

/// Una máquina: los valores de cada regla al inicio, como se calculan a mano.
fn single_keys_step(d: &Data, u: &str) -> Step {
    let mut t = Table::new(Some("Datos y valores de las reglas al inicio"), &["Trabajo", &format!("p ({u})"), "d", "Holgura d − p", "CR d / p", "S/RO", "p / w"]).left(0);
    for j in 0..d.n() {
        let p = d.ops[j][0].pmin();
        let dd = d.due[j];
        let ro = d.rem_ops[j].unwrap_or(1.0).max(1.0);
        t.row(cells![
            &d.names[j],
            tidy(p),
            dd.map(tidy),
            dd.map(|x| tidy(x - p)),
            dd.map(|x| if p > 0.0 { tidy(x / p) } else { f64::INFINITY }),
            dd.map(|x| tidy((x - p) / ro)),
            tidy(p / d.weight[j].max(1e-12))
        ]);
    }
    step(
        "Reglas de prioridad",
        "Cada regla ordena los trabajos por un valor: SPT por el menor p, LPT por el mayor, EDD por la fecha de entrega d, MS por la holgura d − t − p, CR por (d − t) / p, S/RO por la holgura dividida entre las operaciones que faltan y WSPT por p / w. FCFS respeta el orden de llegada. Con prioridades dinámicas, CR, MS y S/RO se recalculan con el tiempo t de cada decisión.",
        vec![t.block()],
    )
}

fn flow_steps(d: &Data, h: FlowMethod, ord: &[usize]) -> Vec<Step> {
    let n = d.n();
    let m = d.wcnames.len();
    let p = |j: usize, k: usize| d.ops[j][k].pmin();
    let seq = ord.iter().map(|&j| d.names[j].as_str()).collect::<Vec<_>>().join(" → ");
    let johnson_table = |a: &[f64], b: &[f64], o: &[usize], la: &str, lb: &str| {
        let pos: Vec<usize> = (0..n).map(|j| o.iter().position(|&x| x == j).unwrap()).collect();
        let front: Vec<bool> = (0..n).map(|j| a[j] < b[j]).collect();
        let mut idx: Vec<usize> = (0..n).collect();
        idx.sort_by(|&x, &y| {
            a[x].min(b[x]).partial_cmp(&a[y].min(b[y])).unwrap().then_with(|| match (front[x], front[y]) {
                (true, true) => pos[x].cmp(&pos[y]),
                (false, false) => pos[y].cmp(&pos[x]),
                (true, false) => std::cmp::Ordering::Less,
                (false, true) => std::cmp::Ordering::Greater,
            })
        });
        let mut t = Table::new(Some("Iteraciones de la regla de Johnson"), &["Iteración", "Trabajo", la, lb, "Menor tiempo", "Va", "Posición"]).left(1).left(5);
        for (it, &j) in idx.iter().enumerate() {
            t.row(cells![it + 1, &d.names[j], tidy(a[j]), tidy(b[j]), tidy(a[j].min(b[j])), if front[j] { "al inicio (grupo U)" } else { "al final (grupo V)" }, pos[j] + 1]);
        }
        t
    };
    match h {
        FlowMethod::Johnson => {
            let (a, b) = johnson_ab(d);
            let (desc, la, lb) = if m == 2 {
                ("Regla de Johnson (óptima con dos máquinas): se busca el menor tiempo de todos; si es de la máquina 1, el trabajo va lo antes posible; si es de la máquina 2, lo más tarde posible. Se retira y se repite.".to_string(), d.wcnames[0].clone(), d.wcnames[1].clone())
            } else if m == 3 {
                (
                    "Regla de Johnson para tres etapas: se forman dos máquinas ficticias, la primera con la suma de los tiempos de las máquinas 1 y 2 y la segunda con la de las máquinas 2 y 3, y se aplica la regla de dos máquinas.".to_string(),
                    format!("{} + {}", d.wcnames[0], d.wcnames[1]),
                    format!("{} + {}", d.wcnames[1], d.wcnames[2]),
                )
            } else {
                (format!("Con {m} máquinas se forman dos máquinas ficticias (sumando la primera y la segunda mitad de los tiempos) y se aplica la regla de Johnson; para m etapas, CDS prueba m − 1 agrupaciones."), "Ficticia 1".to_string(), "Ficticia 2".to_string())
            };
            vec![step("Regla de Johnson", desc, vec![johnson_table(&a, &b, ord, &la, &lb).block()]), step("Secuencia", seq, vec![])]
        }
        FlowMethod::Cds => {
            let mut t = Table::new(Some("Subproblemas de CDS"), &["k", "Secuencia de Johnson", "Cmax"]).left(1);
            let mut first: Option<Table> = None;
            for k in 1..m.max(2) {
                let a: Vec<f64> = (0..n).map(|j| (0..k.min(m)).map(|q| p(j, q)).sum()).collect();
                let b: Vec<f64> = (0..n).map(|j| (m.saturating_sub(k)..m).map(|q| p(j, q)).sum()).collect();
                let o = johnson(&a, &b);
                t.row(cells![k, o.iter().map(|&j| d.names[j].as_str()).collect::<Vec<_>>().join(" → "), tidy(makespan(d, &o))]);
                if k == 1 {
                    first = Some(johnson_table(&a, &b, &o, &d.wcnames[0], &d.wcnames[m - 1]));
                }
            }
            let mut v = vec![step("CDS", "Para k = 1 … m − 1 se suman los tiempos de las primeras k máquinas y de las últimas k, se aplica Johnson a esas dos máquinas ficticias y se queda la secuencia con menor Cmax.", vec![t.block()])];
            if let Some(f) = first {
                v.push(step("Johnson con k = 1", "La primera agrupación: la primera máquina contra la última.", vec![f.block()]));
            }
            v.push(step("Secuencia", seq, vec![]));
            v
        }
        FlowMethod::Palmer => vec![step("Índice de pendiente de Palmer", "Sⱼ = Σₖ (2k − m − 1)·pⱼₖ: los trabajos cuyos tiempos crecen a lo largo de las máquinas van primero (orden decreciente de Sⱼ).", vec![]), step("Secuencia", seq, vec![])],
        FlowMethod::Gupta => vec![step("Índice de Gupta", "sⱼ = eⱼ / mínₖ(pⱼₖ + pⱼ,ₖ₊₁), con eⱼ = 1 si el primer tiempo es menor que el último y −1 si no; orden creciente de sⱼ.", vec![]), step("Secuencia", seq, vec![])],
        FlowMethod::Dannenbring => vec![step("Acceso rápido de Dannenbring", "Dos máquinas ficticias con pesos: aⱼ = Σₖ (m − k + 1)·pⱼₖ y bⱼ = Σₖ k·pⱼₖ; se aplica Johnson.", vec![]), step("Secuencia", seq, vec![])],
        FlowMethod::HundalRajgopal => vec![step("Hundal y Rajgopal", "Extiende a Palmer: calcula tres índices de pendiente (con pesos 2k − m − 1, 2k − m y 2k − m − 2) y se queda la secuencia con menor Cmax.", vec![]), step("Secuencia", seq, vec![])],
        FlowMethod::HoChang => vec![step("Mejora por intercambios", "Parte de la secuencia de CDS e intercambia pares de trabajos mientras baje el Cmax (en la línea de Ho y Chang, que reducen los huecos entre trabajos consecutivos).", vec![]), step("Secuencia", seq, vec![])],
        FlowMethod::Neh => vec![step("NEH", "Ordena los trabajos por tiempo total decreciente y los inserta uno a uno en la posición de la secuencia parcial que da menor Cmax.", vec![]), step("Secuencia", seq, vec![])],
        _ => vec![],
    }
}

// ------------------------------------------------------------------ archivos

fn write_job(m: &JobModel) -> Vec<u8> {
    let mut w = Writer::new();
    let n = m.jobs.len();
    let single = m.problem_type == JobType::SingleMachine;
    let machines: Vec<Machine> = if single { vec![m.machines.first().cloned().unwrap_or(Machine { name: "Máquina".into(), count: 1, ready: 0.0, idle_cost: 0.0, busy_cost: 0.0 })] } else { m.machines.clone() };
    let nm = machines.len();
    let ops: Vec<Vec<String>> = m
        .jobs
        .iter()
        .enumerate()
        .map(|(j, job)| match m.problem_type {
            JobType::FlowShop | JobType::ParallelMachines => (0..nm).map(|k| format!("{}/{}", num(m.times.get(j).and_then(|r| r.get(k)).copied().flatten().unwrap_or(0.0)), k + 1)).collect(),
            JobType::SingleMachine => vec![format!("{}/1", num(job.process.unwrap_or(0.0)))],
            JobType::JobShop => job
                .operations
                .split([',', ';'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| {
                    // la máquina se guarda por número, como WinQSB
                    match s.split_once('/') {
                        Some((a, b)) => {
                            let b = b.trim();
                            let k = machines.iter().position(|x| x.name.eq_ignore_ascii_case(b)).map(|k| (k + 1).to_string()).unwrap_or_else(|| b.to_string());
                            format!("{}/{}", a.trim(), k)
                        }
                        None => s.to_string(),
                    }
                })
                .collect(),
        })
        .collect();
    let maxops = ops.iter().map(|o| o.len()).max().unwrap_or(0).max(1);
    let ty = if m.problem_type == JobType::FlowShop { "1" } else { "0" };
    w.row(&["SCH".to_string(), m.name.clone(), m.time_unit.clone(), n.to_string(), nm.to_string(), maxops.to_string(), ty.into()]);
    let mut h = vec!["Job Number".to_string(), "Job Name".to_string()];
    h.extend((1..=maxops).map(|k| format!("Operation {k}")));
    h.extend(["Ready Time", "Due Date", "Weight", "Priority Index", "Idle Cost", "Busy Cost", "Late Cost", "Early Cost"].map(String::from));
    w.row(&h);
    for (j, job) in m.jobs.iter().enumerate() {
        let mut r = vec![(j + 1).to_string(), job.name.clone()];
        r.extend((0..maxops).map(|k| ops[j].get(k).map(|s| format!("\"{s}\"")).unwrap_or_else(|| "\"\"".into())));
        r.extend([num(job.ready), job.due.map(num).unwrap_or_else(|| " ".into()), num(job.weight), num(job.priority), num(job.idle_cost), num(job.busy_cost), num(job.late_cost), num(job.early_cost)]);
        w.row(&r);
    }
    w.row(&["Machine Number", "Machine Name", "Ready Time", "Idle Cost", "Busy Cost"]);
    for (k, mc) in machines.iter().enumerate() {
        w.row(&[(k + 1).to_string(), mc.name.clone(), num(mc.ready), num(mc.idle_cost), num(mc.busy_cost)]);
    }
    w.bytes()
}

fn read_job(bytes: &[u8]) -> Result<JobModel, ModError> {
    let mut r = Reader::new(bytes);
    let h = r.line("la cabecera")?;
    if !h.get(0).trim().to_ascii_uppercase().starts_with("SCH") {
        return Err(ModError::Format("no es un archivo de programación de trabajos".into()));
    }
    let name = Some(h.get(1).trim()).filter(|s| !s.is_empty()).unwrap_or("Scheduling Problem").to_string();
    let unit = Some(h.get(2).trim()).filter(|s| !s.is_empty()).unwrap_or("minute").to_string();
    let n = parse_num(h.get(3)).unwrap_or(0.0) as usize;
    let nm = parse_num(h.get(4)).unwrap_or(0.0) as usize;
    let mut maxops = parse_num(h.get(5)).unwrap_or(0.0) as usize;
    if maxops < 1 {
        maxops = nm;
    }
    let flow = parse_num(h.get(6)).unwrap_or(0.0) as i64 != 0;
    if n == 0 || nm == 0 || n > 100_000 || nm > 10_000 {
        return Err(ModError::Format("el número de trabajos o de máquinas no es válido".into()));
    }
    r.line("la fila de títulos de los trabajos")?;
    let mut jobs = vec![];
    let mut times = vec![];
    for j in 0..n {
        let l = r.line(&format!("el trabajo {}", j + 1))?;
        let nm_j = Some(l.get(1).trim()).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or(format!("Job {}", j + 1));
        let ops: Vec<String> = (0..maxops).map(|k| l.get(2 + k).trim().trim_matches('"').trim().to_string()).filter(|s| !s.is_empty()).collect();
        let b = 2 + maxops;
        let g = |i: usize| parse_num(l.get(b + i));
        if flow {
            let mut row = vec![Some(0.0); nm];
            for (k, s) in ops.iter().enumerate() {
                let (a, mach) = s.split_once('/').unwrap_or((s.as_str(), ""));
                let kk = mach.trim().parse::<usize>().ok().filter(|x| *x >= 1 && *x <= nm).map(|x| x - 1).unwrap_or(k.min(nm - 1));
                row[kk] = Some(parse_num(a).unwrap_or(0.0));
            }
            times.push(row);
        }
        jobs.push(Job {
            name: nm_j,
            operations: if flow { String::new() } else { ops.join(", ") },
            process: None,
            ready: g(0).unwrap_or(0.0),
            due: g(1),
            weight: g(2).unwrap_or(1.0),
            arrival: None,
            remaining_ops: None,
            priority: g(3).unwrap_or(0.0),
            idle_cost: g(4).unwrap_or(0.0),
            busy_cost: g(5).unwrap_or(0.0),
            late_cost: g(6).unwrap_or(0.0),
            early_cost: g(7).unwrap_or(0.0),
        });
    }
    r.line("la fila de títulos de las máquinas")?;
    let mut machines = vec![];
    for k in 0..nm {
        let l = r.line(&format!("la máquina {}", k + 1))?;
        machines.push(Machine {
            name: Some(l.get(1).trim()).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or(format!("Machine {}", k + 1)),
            count: 1,
            ready: parse_num(l.get(2)).unwrap_or(0.0),
            idle_cost: parse_num(l.get(3)).unwrap_or(0.0),
            busy_cost: parse_num(l.get(4)).unwrap_or(0.0),
        });
    }
    Ok(JobModel { name, problem_type: if flow { JobType::FlowShop } else { JobType::JobShop }, time_unit: unit, jobs, machines, times, setups: vec![] })
}

/// Archivos de LEKIN: el de trabajos (.job) y, si viene pegado a continuación,
/// el de máquinas (.mch: centros, cuántas máquinas tiene cada uno y montajes por estado).
fn read_lekin(txt: &str) -> Result<JobModel, ModError> {
    struct LJob {
        name: String,
        release: f64,
        due: Option<f64>,
        weight: f64,
        ops: Vec<(String, f64, String)>,
    }
    let mut shop = String::new();
    let mut jobs: Vec<LJob> = vec![];
    let mut wcs: Vec<(String, u32, f64, Vec<(String, String, f64)>)> = vec![]; // (nombre, máquinas, disponible, montajes)
    let mut in_wc = false;
    for raw in txt.lines() {
        let line = raw.trim();
        let (key, val) = match line.split_once(':') {
            Some((k, v)) => (k.trim().to_ascii_lowercase(), v.trim()),
            None => continue,
        };
        match key.as_str() {
            "shop" => shop = val.to_ascii_lowercase(),
            "job" => {
                in_wc = false;
                jobs.push(LJob { name: val.to_string(), release: 0.0, due: None, weight: 1.0, ops: vec![] });
            }
            "workcenter" => {
                in_wc = true;
                wcs.push((val.to_string(), 0, 0.0, vec![]));
            }
            "machine" if in_wc => {
                if let Some(w) = wcs.last_mut() {
                    w.1 += 1;
                }
            }
            "release" => {
                let v = parse_num(val).unwrap_or(0.0);
                if in_wc {
                    if let Some(w) = wcs.last_mut() {
                        if w.1 == 0 {
                            w.2 = v;
                        }
                    }
                } else if let Some(j) = jobs.last_mut() {
                    j.release = v;
                }
            }
            "due" => {
                if let Some(j) = jobs.last_mut() {
                    j.due = parse_num(val);
                }
            }
            "weight" => {
                if let Some(j) = jobs.last_mut() {
                    j.weight = parse_num(val).unwrap_or(1.0);
                }
            }
            "oper" => {
                if let Some(j) = jobs.last_mut() {
                    let parts: Vec<&str> = val.split(';').map(str::trim).collect();
                    j.ops.push((parts.first().unwrap_or(&"").to_string(), parts.get(1).and_then(|x| parse_num(x)).unwrap_or(0.0), parts.get(2).unwrap_or(&"A").to_string()));
                }
            }
            "setup" if in_wc => {
                if let Some(w) = wcs.last_mut() {
                    for tri in val.split_whitespace() {
                        let p: Vec<&str> = tri.split(';').collect();
                        if p.len() == 3 {
                            w.3.push((p[0].to_string(), p[1].to_string(), parse_num(p[2]).unwrap_or(0.0)));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if jobs.is_empty() {
        return Err(ModError::Format("el archivo de LEKIN no tiene trabajos".into()));
    }
    // centros de trabajo en orden de aparición
    let mut names: Vec<String> = wcs.iter().map(|w| w.0.clone()).collect();
    for j in &jobs {
        for o in &j.ops {
            if !names.contains(&o.0) {
                names.push(o.0.clone());
            }
        }
    }
    let machines: Vec<Machine> = names
        .iter()
        .map(|nm| {
            let w = wcs.iter().find(|w| &w.0 == nm);
            Machine { name: nm.clone(), count: w.map(|w| w.1.max(1)).unwrap_or(1), ready: w.map(|w| w.2).unwrap_or(0.0), idle_cost: 0.0, busy_cost: 0.0 }
        })
        .collect();
    let mk = |j: &LJob| Job {
        name: j.name.clone(),
        operations: String::new(),
        process: None,
        ready: j.release,
        due: j.due,
        weight: j.weight,
        arrival: None,
        remaining_ops: None,
        priority: 0.0,
        idle_cost: 0.0,
        busy_cost: 0.0,
        late_cost: 0.0,
        early_cost: 0.0,
    };
    let kind = if shop.starts_with("single") || shop.starts_with("one") {
        JobType::SingleMachine
    } else if shop.starts_with("par") {
        JobType::ParallelMachines
    } else if shop.contains("flow") {
        JobType::FlowShop
    } else {
        JobType::JobShop
    };
    let mut model = JobModel { name: "LEKIN".into(), problem_type: kind, time_unit: "unidad".into(), jobs: vec![], machines: machines.clone(), times: vec![], setups: vec![] };
    match kind {
        JobType::SingleMachine => {
            model.jobs = jobs.iter().map(|j| Job { process: Some(j.ops.first().map(|o| o.1).unwrap_or(0.0)), ..mk(j) }).collect();
            model.machines = vec![Machine { count: 1, ..machines[0].clone() }];
            // montajes por estado del centro de trabajo
            if let Some(w) = wcs.first() {
                if !w.3.is_empty() {
                    let st: Vec<String> = jobs.iter().map(|j| j.ops.first().map(|o| o.2.clone()).unwrap_or_default()).collect();
                    model.setups = (0..jobs.len()).map(|a| (0..jobs.len()).map(|b| if a == b { None } else { w.3.iter().find(|x| x.0 == st[a] && x.1 == st[b]).map(|x| x.2) }).collect()).collect();
                }
            }
        }
        JobType::ParallelMachines => {
            model.jobs = jobs.iter().map(mk).collect();
            model.times = jobs.iter().map(|j| names.iter().map(|nm| j.ops.iter().find(|o| &o.0 == nm).map(|o| o.1)).collect()).collect();
        }
        JobType::FlowShop => {
            model.jobs = jobs.iter().map(mk).collect();
            model.times = jobs.iter().map(|j| names.iter().map(|nm| Some(j.ops.iter().find(|o| &o.0 == nm).map(|o| o.1).unwrap_or(0.0))).collect()).collect();
        }
        JobType::JobShop => {
            model.jobs = jobs.iter().map(|j| Job { operations: j.ops.iter().map(|o| format!("{}/{}", num(o.1), o.0)).collect::<Vec<_>>().join(", "), ..mk(j) }).collect();
        }
    }
    Ok(model)
}
