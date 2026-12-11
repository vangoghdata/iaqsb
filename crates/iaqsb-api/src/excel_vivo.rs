//! Excel en vivo: el asistente trabaja en el Excel que la persona tiene abierto, como en
//! clase (rótulos en una columna, datos y fórmulas de verdad en la otra, formatos y
//! colores), o abre o crea un archivo. Con Microsoft Excel en Windows se usa por COM con
//! un guion de PowerShell (como el Solver de Excel). Sin Excel solo se puede crear un
//! archivo .xlsx nuevo con valores y fórmulas (sin formatos).
//!
//! - `excel_status`: libros abiertos, sus hojas, la hoja y la celda activas.
//! - `excel_read {workbook?, sheet?, range?}`: celdas con su texto, valor, fórmula y formato.
//! - `excel_write {workbook?, save_as?, sheet?, new_sheet?, cells, widths?, textboxes?,
//!   notes?, charts?, select?, save?, close?}`: escribe; devuelve lo que quedó (y lo que había antes en
//!   las celdas que cambió).
//!
//! `workbook`: vacío = el libro activo; "new" = un libro nuevo; el nombre de un libro
//! abierto; o la ruta de un archivo (se abre, o se crea si no existe).

use crate::{ApiError, Result};
use serde_json::{json, Value};

fn malo<T>(m: impl Into<String>) -> Result<T> {
    Err(ApiError::BadInput(m.into()))
}

const GUION: &str = r#"param([string]$Pedido, [string]$Respuesta)
$ErrorActionPreference = "Stop"
function Salir($o) {
  $j = $o | ConvertTo-Json -Depth 8 -Compress
  [IO.File]::WriteAllText($Respuesta, $j, (New-Object Text.UTF8Encoding $false))
  exit 0
}
function ColorBGR($hex) {
  $h = "$hex".TrimStart('#')
  if ($h.Length -ne 6) { return $null }
  $r = [Convert]::ToInt32($h.Substring(0,2),16); $g = [Convert]::ToInt32($h.Substring(2,2),16); $b = [Convert]::ToInt32($h.Substring(4,2),16)
  return $r + 256*$g + 65536*$b
}
function Hex($bgr) {
  $b = [int]$bgr
  return ('#{0:X2}{1:X2}{2:X2}' -f ($b -band 255), (($b -shr 8) -band 255), (($b -shr 16) -band 255))
}
try {
  $p = Get-Content -Raw -Encoding UTF8 -LiteralPath $Pedido | ConvertFrom-Json
  $xl = $null
  try { $xl = [Runtime.InteropServices.Marshal]::GetActiveObject("Excel.Application") } catch { }
  if (-not $xl) {
    if ($p.action -eq "status") { Salir @{ ok = $true; running = $false; workbooks = @() } }
    try { $xl = New-Object -ComObject Excel.Application } catch { Salir @{ ok = $false; error = "NO_EXCEL" } }
    $script:iniciado = $true
    if ($p.action -eq "write") { $xl.Visible = $true }
  }
  $guardarComo = $null
  function Libro($ref) {
    if (-not $ref) {
      if ($xl.Workbooks.Count -gt 0 -and $xl.ActiveWorkbook) { return $xl.ActiveWorkbook }
      $script:nuevo = $true
      return $xl.Workbooks.Add()
    }
    if ($ref -eq "new") { $script:nuevo = $true; return $xl.Workbooks.Add() }
    foreach ($w in $xl.Workbooks) { if ($w.Name -ieq $ref -or $w.FullName -ieq $ref) { return $w } }
    if (Test-Path -LiteralPath $ref) { $script:abierto = $true; return $xl.Workbooks.Open($ref) }
    if ($ref -match '[\\/]' -or $ref -match '\.xls[xm]?$') { $script:guardarComo = $ref; $script:nuevo = $true; return $xl.Workbooks.Add() }
    throw "NO_LIBRO: no está abierto el libro «$ref»"
  }
  function Hoja($wb, $nombre, $nueva) {
    # en un libro recién creado, la hoja vacía que trae se usa (con el nombre pedido)
    if ($script:nuevo -and $wb.Worksheets.Count -eq 1 -and ($nueva -or $nombre)) {
      $ws = $wb.Worksheets.Item(1)
      try { $ws.Name = $(if ($nueva) { $nueva } else { $nombre }) } catch { }
      return $ws
    }
    if ($nueva) {
      $ws = $wb.Worksheets.Add([Type]::Missing, $wb.Worksheets.Item($wb.Worksheets.Count))
      try { $ws.Name = $nueva } catch { }
      return $ws
    }
    if ($nombre) {
      foreach ($s in $wb.Worksheets) { if ($s.Name -ieq $nombre) { return $s } }
      $ws = $wb.Worksheets.Add([Type]::Missing, $wb.Worksheets.Item($wb.Worksheets.Count))
      try { $ws.Name = $nombre } catch { }
      return $ws
    }
    return $wb.ActiveSheet
  }
  function Celda($c) {
    $o = [ordered]@{ cell = $c.Address($false, $false); text = [string]$c.Text }
    $v = $c.Value2
    if ($null -ne $v) { $o.value = $v }
    if ($c.HasFormula) { $o.formula = [string]$c.Formula; $o.formula_local = [string]$c.FormulaLocal }
    $nf = [string]$c.NumberFormat
    if ($nf -and $nf -ne "General") { $o.format = $nf }
    if ($c.Interior.ColorIndex -ne -4142) { $o.fill = Hex $c.Interior.Color }
    if ($c.Font.Bold -eq $true) { $o.bold = $true }
    return $o
  }
  function Libros {
    $l = @()
    foreach ($w in $xl.Workbooks) {
      $hs = @(); foreach ($s in $w.Worksheets) { $hs += [string]$s.Name }
      $l += [ordered]@{ name = [string]$w.Name; path = [string]$w.FullName; saved = [bool]$w.Saved; sheets = $hs; active_sheet = [string]$w.ActiveSheet.Name }
    }
    return ,$l
  }

  if ($p.action -eq "status") {
    $act = $null
    if ($xl.ActiveWorkbook) {
      $act = [ordered]@{ workbook = [string]$xl.ActiveWorkbook.Name; sheet = [string]$xl.ActiveSheet.Name; cell = [string]$xl.ActiveCell.Address($false, $false); used = [string]$xl.ActiveSheet.UsedRange.Address($false, $false) }
    }
    Salir ([ordered]@{ ok = $true; running = $true; version = [string]$xl.Version; workbooks = (Libros); active = $act })
  }

  if ($p.action -eq "read") {
    $wb = Libro $p.workbook
    $ws = Hoja $wb $p.sheet $null
    # (asignar un rango desde un «if» lo convierte en una lista de celdas: por eso va así)
    if ($p.range) { $rg = $ws.Range($p.range) } else { $rg = $ws.UsedRange }
    $celdas = @(); $n = 0
    $filas = [Math]::Min($rg.Rows.Count, 300); $cols = [Math]::Min($rg.Columns.Count, 40)
    for ($i = 1; $i -le $filas; $i++) {
      for ($j = 1; $j -le $cols; $j++) {
        $c = $rg.Cells.Item($i, $j)
        if ($null -ne $c.Value2 -or $c.HasFormula) { $celdas += (Celda $c); $n++ }
        if ($n -ge 2000) { break }
      }
      if ($n -ge 2000) { break }
    }
    $formas = @()
    foreach ($sh in $ws.Shapes) {
      $t = ""; try { $t = [string]$sh.TextFrame2.TextRange.Text } catch { }
      $formas += [ordered]@{ name = [string]$sh.Name; cell = [string]$sh.TopLeftCell.Address($false, $false); text = $t }
    }
    $info = [ordered]@{ ok = $true; workbook = [string]$wb.Name; path = [string]$wb.FullName; sheet = [string]$ws.Name; range = [string]$rg.Address($false, $false); cells = $celdas; shapes = $formas; truncated = ($n -ge 2000 -or $rg.Rows.Count -gt 300 -or $rg.Columns.Count -gt 40) }
    # un archivo que se abrió solo para leerlo se vuelve a cerrar (y Excel, si se abrió para esto)
    if ($script:abierto) { $null = $wb.Close($false); if ($script:iniciado -and $xl.Workbooks.Count -eq 0) { $xl.Quit() } }
    Salir $info
  }

  if ($p.action -eq "write") {
    $wb = Libro $p.workbook
    if ($p.save_as) { $guardarComo = $p.save_as }
    $ws = Hoja $wb $p.sheet $p.new_sheet
    $antes = @(); $hechas = @()
    foreach ($c in @($p.cells)) {
      $r = $ws.Range($c.cell)
      if ($r.Cells.Count -eq 1 -and ($null -ne $r.Value2 -or $r.HasFormula)) {
        $a = [ordered]@{ cell = $r.Address($false, $false); text = [string]$r.Text }
        if ($r.HasFormula) { $a.formula = [string]$r.Formula }
        $antes += $a
      }
      $f = $c.formula
      if ($null -eq $f -and $c.value -is [string] -and $c.value.StartsWith("=")) { $f = $c.value }
      if ($f) {
        if (-not "$f".StartsWith("=")) { $f = "=" + $f }
        $ok = $false
        try { $r.Formula2 = $f; $ok = $true } catch { }
        if (-not $ok) { try { $r.Formula = $f; $ok = $true } catch { } }
        if (-not $ok) { try { $r.FormulaLocal = $f; $ok = $true } catch { } }
        if (-not $ok) { throw "FORMULA: Excel no aceptó la fórmula $f en $($c.cell)" }
        # nombres en español (DISTR.NORM.ESTAND.INV, REDONDEAR.MAS…): como inglés dan #¿NOMBRE?;
        # se escriben como fórmula local, con «;» si el separador de listas del equipo es «;»
        if ([string]$r.Cells.Item(1,1).Text -match '^#(NOMBRE|NAME|¿NOMBRE)') {
          $sep = $xl.International(5)
          $loc = $f
          if ($sep -eq ";") { $loc = $f -replace ',', ';' }
          try { $r.FormulaLocal = $loc } catch { try { $r.FormulaLocal = $f } catch { } }
        }
      } elseif ($null -ne $c.value) {
        # ConvertFrom-Json (PowerShell 5) da Decimal para 0.25, y Excel no lo acepta por COM
        $v = $c.value
        if ($v -is [decimal] -or $v -is [int] -or $v -is [long] -or $v -is [double] -or $v -is [single]) { $r.Value2 = [double]$v }
        elseif ($v -is [bool]) { $r.Value2 = [bool]$v }
        else { $r.Value2 = [string]$v }
      } elseif ($c.clear) {
        $null = $r.ClearContents()
      }
      if ($c.format) { try { $r.NumberFormat = $c.format } catch { $r.NumberFormatLocal = $c.format } }
      if ($null -ne $c.bold) { $r.Font.Bold = [bool]$c.bold }
      if ($null -ne $c.italic) { $r.Font.Italic = [bool]$c.italic }
      if ($c.size) { $r.Font.Size = [double]$c.size }
      if ($c.fill) { if ($c.fill -eq "none") { $r.Interior.ColorIndex = -4142 } else { $r.Interior.Color = (ColorBGR $c.fill) } }
      if ($c.color) { $r.Font.Color = (ColorBGR $c.color) }
      if ($c.align) { $al = @{ left = -4131; center = -4108; right = -4152 }[[string]$c.align]; if ($al) { $r.HorizontalAlignment = $al } }
      if ($c.border) { $r.Borders.LineStyle = 1 }
      if ($c.wrap) { $r.WrapText = $true }
      if ($c.merge) { $null = $r.Merge() }
      $hechas += $r.Address($false, $false)
    }
    if ($p.widths) { foreach ($k in $p.widths.PSObject.Properties) { $ws.Columns.Item($k.Name).ColumnWidth = [double]$k.Value } }
    foreach ($t in @($p.textboxes)) {
      if (-not $t) { continue }
      $cel = $ws.Range($t.cell)
      $w = if ($t.width) { [double]$t.width } else { 260 }; $h = if ($t.height) { [double]$t.height } else { 46 }
      $sh = $ws.Shapes.AddTextbox(1, $cel.Left, $cel.Top, $w, $h)
      $sh.TextFrame2.TextRange.Text = [string]$t.text
      $sh.TextFrame2.TextRange.Font.Size = if ($t.size) { [double]$t.size } else { 14 }
      $sh.Line.Visible = 0
      try { $sh.Fill.Visible = 0 } catch { }
    }
    # gráficas como en clase: carta de control (líneas), Pareto (columnas + % acumulado en el eje
    # secundario), histograma (columnas), dispersión
    $graficas = @()
    foreach ($g in @($p.charts)) {
      if (-not $g) { continue }
      $cel = $ws.Range($(if ($g.cell) { $g.cell } else { "J2" }))
      $w = if ($g.width) { [double]$g.width } else { 480 }; $h = if ($g.height) { [double]$g.height } else { 280 }
      $tipos = @{ line = 4; line_markers = 65; column = 51; bar = 57; scatter = -4169; scatter_lines = 74; area = 1; pie = 5 }
      $base = $tipos[[string]$(if ($g.type -and $g.type -ne "pareto") { $g.type } else { "column" })]
      if (-not $base) { $base = 4 }
      $forma = $null
      try { $forma = $ws.Shapes.AddChart2(-1, $base, $cel.Left, $cel.Top, $w, $h) } catch { $forma = $ws.Shapes.AddChart($base, $cel.Left, $cel.Top, $w, $h) }
      $ch = $forma.Chart
      while ($ch.SeriesCollection().Count -gt 0) { $null = $ch.SeriesCollection(1).Delete() }
      $k = 0
      foreach ($se in @($g.series)) {
        if (-not $se) { continue }
        $k++
        $s = $ch.SeriesCollection().NewSeries()
        if ($se.name) { $s.Name = [string]$se.name }
        $s.Values = $ws.Range([string]$se.values)
        $cats = if ($se.categories) { $se.categories } else { $g.categories }
        if ($cats) { $s.XValues = $ws.Range([string]$cats) }
        $t = [string]$se.type
        if ($g.type -eq "pareto" -and -not $t) { $t = $(if ($k -eq 1) { "column" } else { "line_markers" }) }
        if ($t -and $tipos[$t]) { $s.ChartType = $tipos[$t] }
        if ($se.secondary -or ($g.type -eq "pareto" -and $k -gt 1)) { $s.AxisGroup = 2 }
        if ($se.color) { try { $s.Format.Line.ForeColor.RGB = (ColorBGR $se.color); if ($t -eq "column" -or $base -eq 51) { $s.Format.Fill.ForeColor.RGB = (ColorBGR $se.color) } } catch { } }
        if ($se.dash) { try { $s.Format.Line.DashStyle = 4 } catch { } }
      }
      if ($g.title) { $ch.HasTitle = $true; $ch.ChartTitle.Text = [string]$g.title }
      try {
        if ($g.x_title) { $ax = $ch.Axes(1); $ax.HasTitle = $true; $ax.AxisTitle.Text = [string]$g.x_title }
        if ($g.y_title) { $ax = $ch.Axes(2); $ax.HasTitle = $true; $ax.AxisTitle.Text = [string]$g.y_title }
        if ($null -ne $g.y_min) { $ch.Axes(2).MinimumScale = [double]$g.y_min }
        if ($null -ne $g.y_max) { $ch.Axes(2).MaximumScale = [double]$g.y_max }
        if ($g.type -eq "pareto") { $ch.Axes(2, 2).MaximumScale = 1; $ch.Axes(2, 2).TickLabels.NumberFormat = "0%" }
      } catch { }
      $ch.HasLegend = $(if ($null -ne $g.legend) { [bool]$g.legend } else { $true })
      $graficas += [ordered]@{ name = [string]$forma.Name; cell = [string]$cel.Address($false, $false); series = $k }
    }
    foreach ($nt in @($p.notes)) {
      if (-not $nt) { continue }
      $cel = $ws.Range($nt.cell)
      if ($cel.Comment) { $null = $cel.Comment.Delete() }
      $null = $cel.AddComment([string]$nt.text)
    }
    $xl.Calculate()
    $resultado = @()
    foreach ($dir in $hechas) { foreach ($c in $ws.Range($dir).Cells) { $resultado += (Celda $c); if ($resultado.Count -ge 400) { break } } }
    $guardado = $null
    if ($guardarComo) {
      $xl.DisplayAlerts = $false
      $fmt = 51; if ($guardarComo -match '\.xlsm$') { $fmt = 52 }
      $wb.SaveAs($guardarComo, $fmt)
      $xl.DisplayAlerts = $true
      $guardado = [string]$wb.FullName
    } elseif ($p.save -and $wb.Path) { $wb.Save(); $guardado = [string]$wb.FullName }
    try {
      $xl.Visible = $true
      $null = $wb.Activate(); $null = $ws.Activate()
      $sel = if ($p.select) { $p.select } elseif ($hechas.Count) { $hechas[$hechas.Count - 1] } else { $null }
      if ($sel) { $null = $ws.Range($sel).Select() }
    } catch { }
    $info = [ordered]@{ ok = $true; workbook = [string]$wb.Name; path = [string]$wb.FullName; saved_to = $guardado; sheet = [string]$ws.Name; cells = $resultado; overwritten = $antes; charts = $graficas }
    if ($p.close) {
      $null = $wb.Close($false)
      if ($xl.Workbooks.Count -eq 0) { $xl.Quit() }
      $info.closed = $true
    }
    Salir $info
  }
  Salir @{ ok = $false; error = "acción desconocida: $($p.action)" }
} catch {
  Salir @{ ok = $false; error = [string]$_.Exception.Message }
}
"#;

/// Corre el guion con el pedido y devuelve la respuesta (Windows con Excel).
fn correr(pedido: &Value) -> Result<Value> {
    let dir = std::env::temp_dir().join(format!(
        "nativo-excel-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).map_err(|e| ApiError::BadInput(e.to_string()))?;
    let (f_pedido, f_resp, f_guion) = (dir.join("pedido.json"), dir.join("respuesta.json"), dir.join("excel.ps1"));
    std::fs::write(&f_pedido, serde_json::to_vec(pedido).unwrap()).map_err(|e| ApiError::BadInput(e.to_string()))?;
    // con BOM para que PowerShell 5 lea bien las tildes del guion
    let mut g = vec![0xEF, 0xBB, 0xBF];
    g.extend_from_slice(GUION.as_bytes());
    std::fs::write(&f_guion, g).map_err(|e| ApiError::BadInput(e.to_string()))?;
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-STA", "-ExecutionPolicy", "Bypass", "-File"]).arg(&f_guion).arg("-Pedido").arg(&f_pedido).arg("-Respuesta").arg(&f_resp);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().map_err(|e| ApiError::BadInput(format!("no se pudo abrir PowerShell: {e}")))?;
    let resp = std::fs::read_to_string(&f_resp);
    let _ = std::fs::remove_dir_all(&dir);
    let v: Value = match resp {
        Ok(t) => serde_json::from_str(t.trim_start_matches('\u{feff}')).map_err(|e| ApiError::BadInput(format!("respuesta de Excel ilegible: {e}")))?,
        Err(_) => {
            let txt = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
            return malo(format!("Excel no respondió: {}", txt.lines().filter(|l| !l.trim().is_empty()).take(4).collect::<Vec<_>>().join(" ")));
        }
    };
    if v["ok"] == false {
        let e = v["error"].as_str().unwrap_or("error").to_string();
        if e == "NO_EXCEL" {
            return malo("no se encontró Microsoft Excel en este equipo");
        }
        return malo(e.trim_start_matches("NO_LIBRO: ").trim_start_matches("FORMULA: ").to_string());
    }
    Ok(v)
}

fn con_accion(args: &Value, accion: &str) -> Value {
    let mut p = if args.is_object() { args.clone() } else { json!({}) };
    p["action"] = json!(accion);
    if let Some(o) = p.as_object_mut() {
        o.remove("lang");
        o.remove("language");
    }
    p
}

pub fn status(args: &Value) -> Result<Value> {
    if !cfg!(windows) {
        return Ok(json!({"running": false, "available": false, "note": "Excel en vivo funciona en Windows con Microsoft Excel; aquí solo se pueden crear archivos .xlsx nuevos con excel_write y save_as."}));
    }
    let mut v = correr(&con_accion(args, "status"))?;
    v["available"] = json!(true);
    Ok(v)
}

pub fn read(args: &Value) -> Result<Value> {
    if !cfg!(windows) {
        // sin Excel: un archivo .xlsx se lee con su contenido (valores, sin fórmulas)
        let ruta = args.get("workbook").and_then(|v| v.as_str()).unwrap_or("");
        if ruta.is_empty() {
            return malo("Excel en vivo funciona en Windows con Microsoft Excel; indica la ruta de un archivo .xlsx en workbook");
        }
        let b = std::fs::read(ruta).map_err(|e| ApiError::BadInput(format!("{ruta}: {e}")))?;
        let hojas = iaqsb_core::xlsx::read(&b).map_err(ApiError::BadInput)?;
        let quiero = args.get("sheet").and_then(|v| v.as_str());
        let h = hojas.iter().find(|h| quiero.is_none_or(|q| h.name.eq_ignore_ascii_case(q))).ok_or_else(|| ApiError::BadInput("no está esa hoja".into()))?;
        let mut celdas = vec![];
        for (i, fila) in h.rows.iter().enumerate() {
            for (j, c) in fila.iter().enumerate() {
                let t = c.text();
                if !t.is_empty() {
                    celdas.push(json!({"cell": format!("{}{}", columna(j), i + 1), "text": t}));
                }
            }
        }
        return Ok(json!({"workbook": ruta, "sheet": h.name, "cells": celdas, "note": "leído del archivo, sin fórmulas ni formatos"}));
    }
    correr(&con_accion(args, "read"))
}

fn columna(mut j: usize) -> String {
    let mut s = String::new();
    j += 1;
    while j > 0 {
        let r = (j - 1) % 26;
        s.insert(0, (b'A' + r as u8) as char);
        j = (j - 1) / 26;
    }
    s
}

/// «B12» → (fila 11, columna 1), desde 0.
fn posicion(dir: &str) -> Option<(usize, usize)> {
    let dir = dir.trim().trim_start_matches('$').replace('$', "");
    let letras: String = dir.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let num: usize = dir[letras.len()..].parse().ok()?;
    if letras.is_empty() || num == 0 {
        return None;
    }
    let mut col = 0usize;
    for c in letras.to_ascii_uppercase().chars() {
        col = col * 26 + (c as usize - 'A' as usize + 1);
    }
    Some((num - 1, col - 1))
}

pub fn write(args: &Value) -> Result<Value> {
    if args.get("cells").and_then(|v| v.as_array()).is_none_or(|a| a.is_empty()) && args.get("textboxes").is_none() && args.get("new_sheet").is_none() && args.get("charts").is_none() {
        return malo("falta cells: [{cell, value | formula, format?, bold?, fill?…}]");
    }
    if cfg!(windows) {
        return correr(&con_accion(args, "write"));
    }
    // sin Excel: un archivo nuevo con valores y fórmulas (las fórmulas en inglés: Excel las calcula al abrir)
    let ruta = args.get("save_as").or_else(|| args.get("workbook")).and_then(|v| v.as_str()).unwrap_or("");
    if ruta.is_empty() || !ruta.to_lowercase().ends_with(".xlsx") {
        return malo("sin Microsoft Excel (Windows) solo se puede crear un archivo nuevo: indica save_as con la ruta .xlsx");
    }
    let mut filas: Vec<Vec<iaqsb_core::xlsx::Cell>> = vec![];
    for c in args["cells"].as_array().into_iter().flatten() {
        let Some((f, col)) = c["cell"].as_str().and_then(posicion) else { continue };
        while filas.len() <= f {
            filas.push(vec![]);
        }
        while filas[f].len() <= col {
            filas[f].push(iaqsb_core::xlsx::Cell::Empty);
        }
        let formula = c["formula"].as_str().map(str::to_string).or_else(|| c["value"].as_str().filter(|s| s.starts_with('=')).map(str::to_string));
        filas[f][col] = if let Some(fm) = formula {
            iaqsb_core::xlsx::Cell::Formula(fm.trim_start_matches('=').to_string())
        } else if let Some(n) = c["value"].as_f64() {
            if c["fill"].is_string() {
                iaqsb_core::xlsx::Cell::Input(n)
            } else {
                iaqsb_core::xlsx::Cell::Num(n)
            }
        } else if let Some(s) = c["value"].as_str() {
            iaqsb_core::xlsx::Cell::Text(s.to_string())
        } else {
            iaqsb_core::xlsx::Cell::Empty
        };
    }
    let nombre = args.get("new_sheet").or_else(|| args.get("sheet")).and_then(|v| v.as_str()).unwrap_or("Hoja1").to_string();
    let b = iaqsb_core::xlsx::write(&[iaqsb_core::xlsx::Sheet { name: nombre.clone(), rows: filas, header_rows: 0, names: vec![] }]);
    std::fs::write(ruta, &b).map_err(|e| ApiError::BadInput(format!("{ruta}: {e}")))?;
    Ok(json!({"saved_to": ruta, "sheet": nombre, "note": "archivo nuevo creado sin Excel: valores y fórmulas, sin formatos ni colores"}))
}

#[cfg(test)]
mod pruebas {
    #[test]
    fn direcciones() {
        assert_eq!(super::posicion("B12"), Some((11, 1)));
        assert_eq!(super::posicion("$AA$3"), Some((2, 26)));
        assert_eq!(super::columna(27), "AB");
    }
}
