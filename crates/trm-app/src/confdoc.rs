//! Einstellungsdateien als Formular: YAML, TOML, JSON und `.properties` lesen, einzelne Werte an Ort und Stelle ändern.
//! Kommentare, Reihenfolge und Schreibweise bleiben, weil nie die ganze Datei neu geschrieben wird, sondern nur die Stelle des Werts.

use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::ops::Range;

/// Mehr Felder zeigt kein Formular sinnvoll an; der Rest steht in der Textansicht.
const MAX_ENTRIES: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Yaml,
    Toml,
    Json,
    Properties,
    /// Nur als Text zu bearbeiten.
    Text,
}

pub fn format_of(name: &str) -> Option<Format> {
    Some(match name.rsplit_once('.')?.1.to_lowercase().as_str() {
        "yml" | "yaml" => Format::Yaml,
        "toml" => Format::Toml,
        "json" | "json5" | "jsonc" => Format::Json,
        "properties" => Format::Properties,
        "conf" | "cfg" | "ini" | "txt" => Format::Text,
        _ => return None,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct Problem {
    pub line: usize,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    Plain,
    Single,
    Double,
    /// Liste in einer Zeile oder untereinander.
    Flow,
    Block,
    /// Hinter dem Schlüssel steht noch nichts.
    Missing,
}

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub path: Vec<String>,
    /// `bool`, `number`, `text` oder `list`.
    pub kind: &'static str,
    pub value: Value,
    pub line: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub comment: String,
    /// Nur in der Textansicht änderbar.
    pub fixed: bool,
    #[serde(skip)]
    span: Range<usize>,
    #[serde(skip)]
    style: Style,
}

fn line_of(text: &str, at: usize) -> usize {
    text.as_bytes()[..at.min(text.len())].iter().filter(|b| **b == b'\n').count() + 1
}

/// Der Kommentar direkt über einer Zeile, sonst der dahinter.
fn comment(lines: &[&str], line: usize, marks: &[&str], inline: bool) -> String {
    let strip = |l: &str| -> Option<String> {
        let t = l.trim();
        marks
            .iter()
            .find_map(|m| t.strip_prefix(m))
            .map(|r| r.trim_start_matches(['#', '/', '*']).trim().to_string())
    };
    let mut out = Vec::new();
    let mut i = line.saturating_sub(1);
    while i > 0 {
        let Some(c) = lines.get(i - 1).and_then(|l| strip(l)) else { break };
        // Trennlinien aus Zeichen sind Schmuck.
        if c.chars().any(char::is_alphanumeric) {
            out.push(c);
        }
        i -= 1;
        if out.len() >= 12 {
            break;
        }
    }
    out.reverse();
    if out.is_empty() && inline {
        if let Some(c) = lines.get(line - 1).and_then(|l| l.rsplit_once(" #")).map(|(_, c)| c.trim()) {
            if !c.contains(['"', '\'']) {
                out.push(c.to_string());
            }
        }
    }
    out.join("\n").chars().take(800).collect()
}

/// Wahr/Falsch-Wörter, die Minecraft-Plugins kennen (YAML 1.1).
const WORDS: [(&str, &str); 3] = [("true", "false"), ("yes", "no"), ("on", "off")];

fn word(s: &str) -> Option<bool> {
    let l = s.to_ascii_lowercase();
    WORDS.iter().find_map(|(t, f)| {
        if l == *t {
            Some(true)
        } else if l == *f {
            Some(false)
        } else {
            None
        }
    })
}

/// Eine Zahl, die sich ohne Verlust zurückschreiben lässt. `007` und `1_000` bleiben Text.
fn number(s: &str) -> Option<Value> {
    let d = s.strip_prefix('-').unwrap_or(s);
    if d.is_empty() || !d.starts_with(|c: char| c.is_ascii_digit()) || (d.len() > 1 && d.starts_with('0') && !d.starts_with("0.")) {
        return None;
    }
    let v: Value = serde_json::from_str(s).ok()?;
    v.is_number().then_some(v)
}

fn scalar(s: &str, plain: bool, words: bool) -> (&'static str, Value) {
    if plain {
        let b = if words {
            word(s)
        } else {
            match s {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            }
        };
        if let Some(b) = b {
            return ("bool", b.into());
        }
        if let Some(n) = number(s) {
            return ("number", n);
        }
    }
    ("text", s.into())
}

pub struct Doc {
    pub entries: Vec<Entry>,
    /// Mehr, als das Formular zeigt.
    pub more: bool,
}

pub fn read(text: &str, f: Format) -> Result<Doc, Problem> {
    let mut entries = match f {
        Format::Yaml => yaml(text)?,
        Format::Toml => toml(text)?,
        Format::Json => Json::read(text)?,
        Format::Properties => props(text),
        Format::Text => vec![],
    };
    let more = entries.len() > MAX_ENTRIES;
    entries.truncate(MAX_ENTRIES);
    Ok(Doc { entries, more })
}

// ---------- YAML ----------

/// Tabulatoren und schiefe Einrückung sind die häufigsten Fehler. Beides lässt sich genau benennen.
fn yaml_why(text: &str, line: usize, info: &str) -> Problem {
    let lines: Vec<&str> = text.lines().collect();
    let indent = |l: &str| l.len() - l.trim_start_matches([' ', '\t']).len();
    if let Some(i) = lines
        .iter()
        .take(line + 1)
        .position(|l| l[..indent(l)].contains('\t') && !l.trim().is_empty())
    {
        return Problem {
            line: i + 1,
            message: "Am Zeilenanfang steht ein Tabulator. YAML erlaubt zum Einrücken nur Leerzeichen.".into(),
            hint: Some("Ersetze den Tabulator durch Leerzeichen, meist zwei je Ebene.".into()),
        };
    }
    // Ebenen bis zur Fehlerstelle nachbauen.
    let real = |l: &str| !l.trim().is_empty() && !l.trim_start().starts_with('#');
    let mut levels: Vec<usize> = Vec::new();
    for (i, l) in lines.iter().enumerate().filter(|(_, l)| real(l)) {
        if i > line {
            break;
        }
        let n = indent(l);
        let popped = levels.last().is_some_and(|x| n < *x);
        while levels.last().is_some_and(|x| n < *x) {
            levels.pop();
        }
        if levels.last() != Some(&n) {
            if popped && i + 1 + 1 >= line {
                let ok: Vec<String> = levels.iter().rev().take(3).map(ToString::to_string).collect();
                return Problem {
                    line: i + 1,
                    message: format!("Diese Zeile ist falsch eingerückt: Am Anfang stehen {n} Leerzeichen."),
                    hint: Some(format!(
                        "Zu den Zeilen darüber passen {} Leerzeichen.",
                        if ok.is_empty() { "0".into() } else { ok.join(" oder ") }
                    )),
                };
            }
            levels.push(n);
        }
    }
    let at = lines.get(line.saturating_sub(1)).copied().unwrap_or("");
    let low = info.to_lowercase();
    let (message, hint): (&str, &str) = if low.contains("mapping values are not allowed") {
        (
            "Hier steht ein Doppelpunkt, wo keiner sein darf.",
            "Meist ist die Zeile zu weit eingerückt, oder ein Text mit Doppelpunkt braucht Anführungszeichen.",
        )
    } else if low.contains("quoted scalar") || low.contains("end of stream") && at.contains(['"', '\'']) {
        (
            "Ein Anführungszeichen wurde nicht geschlossen.",
            "Setze am Ende des Textes dasselbe Anführungszeichen wie am Anfang.",
        )
    } else if low.contains("cannot start any token") || low.contains("unexpected character") {
        (
            "Dieses Zeichen darf hier nicht am Anfang stehen.",
            "Setze den Text in Anführungszeichen, zum Beispiel \"&aHallo\".",
        )
    } else if low.contains("flow sequence") || low.contains("flow mapping") || low.contains("',' or") {
        (
            "Eine Klammer wurde nicht geschlossen oder es fehlt ein Komma.",
            "Prüfe [ ] und { } in dieser Zeile und den Zeilen davor.",
        )
    } else if low.contains("undefined alias") || low.contains("unknown anchor") {
        (
            "Ein * am Anfang verweist auf etwas, das es nicht gibt.",
            "Setze den Text in Anführungszeichen.",
        )
    } else if low.contains("duplicate") {
        ("Dieser Schlüssel steht doppelt.", "Lösche eine der beiden Zeilen.")
    } else if low.contains("expected") && !at.contains(':') {
        ("Hier fehlt ein Doppelpunkt.", "Eine Einstellung sieht so aus: name: wert")
    } else {
        (
            "Diese Stelle ist kein gültiges YAML.",
            "Vergleiche Einrückung und Doppelpunkte mit den Zeilen darüber.",
        )
    };
    Problem {
        line,
        message: message.into(),
        hint: Some(hint.into()),
    }
}

enum Frame {
    Map {
        key: Option<(String, usize, usize)>,
        seen: BTreeMap<String, usize>,
    },
    Seq {
        n: usize,
        items: Vec<(Value, Range<usize>)>,
        simple: bool,
        span: Range<usize>,
        block: bool,
    },
}

fn yaml(text: &str) -> Result<Vec<Entry>, Problem> {
    use saphyr_parser::{Event, Parser, ScalarStyle};
    // Der Leser zählt Zeichen, nicht Bytes.
    let mut at: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    at.push(text.len());
    let byte = |c: usize| at.get(c).copied().unwrap_or(text.len());
    let lines: Vec<&str> = text.lines().collect();
    let (mut out, mut stack, mut path): (Vec<Entry>, Vec<Frame>, Vec<String>) = (vec![], vec![], vec![]);
    let mut docs = 0;
    // Nach einem Wert: in der Zuordnung ist als Nächstes wieder ein Schlüssel dran.
    fn done(stack: &mut [Frame], path: &mut Vec<String>) {
        match stack.last_mut() {
            Some(Frame::Map { key, .. }) => {
                if key.take().is_some() {
                    path.pop();
                }
            }
            Some(Frame::Seq { n, .. }) => *n += 1,
            _ => {}
        }
    }
    for ev in Parser::new_from_str(text) {
        let (ev, sp) = ev.map_err(|e| yaml_why(text, e.marker().line(), e.info()))?;
        let (s, e) = (byte(sp.start.index()), byte(sp.end.index()));
        // Ein Schlüssel, der selbst eine Liste oder Zuordnung ist, passt in kein Formular.
        let is_key = matches!(stack.last(), Some(Frame::Map { key: None, .. }));
        match ev {
            Event::DocumentStart(_) => {
                docs += 1;
                if docs > 1 {
                    return Ok(vec![]);
                }
            }
            Event::Scalar(v, style, _, tag) => {
                let line = sp.start.line();
                if is_key {
                    if let Some(Frame::Map { key, seen }) = stack.last_mut() {
                        if let Some(first) = seen.insert(v.to_string(), line) {
                            return Err(Problem {
                                line,
                                message: format!("„{v}“ steht hier zum zweiten Mal, zuerst in Zeile {first}. Der Server liest nur einen der beiden Werte."),
                                hint: Some("Lösche eine der beiden Zeilen.".into()),
                            });
                        }
                        *key = Some((v.to_string(), line, e));
                    }
                    path.push(v.to_string());
                    continue;
                }
                let style = match style {
                    ScalarStyle::Plain => Some(Style::Plain),
                    ScalarStyle::SingleQuoted => Some(Style::Single),
                    ScalarStyle::DoubleQuoted => Some(Style::Double),
                    _ => None,
                };
                let raw = text.get(s..e).unwrap_or("");
                // Manche Leser zählen Leerraum hinter dem Wert mit.
                let span = s..s + raw.trim_end().len();
                let plain = style == Some(Style::Plain);
                let (kind, value) = scalar(&v, plain, true);
                match stack.last_mut() {
                    Some(Frame::Seq { items, simple, .. }) => {
                        items.push((value, span));
                        *simple &= style.is_some() && tag.is_none() && !v.contains('\n');
                    }
                    Some(Frame::Map {
                        key: Some((_, kline, kend)),
                        ..
                    }) => {
                        let empty = plain && (v.is_empty() || v == "~" && raw.is_empty());
                        let (span, st) = if empty {
                            let colon = text[*kend..].find(':').map_or(*kend, |i| kend_plus(*kend, i));
                            (colon..colon, Style::Missing)
                        } else {
                            (span, style.unwrap_or(Style::Block))
                        };
                        out.push(Entry {
                            path: path.clone(),
                            kind: if empty { "text" } else { kind },
                            value: if empty { "".into() } else { value },
                            line: *kline,
                            comment: comment(&lines, *kline, &["#"], true),
                            fixed: style.is_none() || tag.is_some() || raw.trim_end().contains('\n'),
                            span,
                            style: st,
                        });
                    }
                    _ => {}
                }
                done(&mut stack, &mut path);
            }
            Event::Alias(_) => {
                if is_key {
                    return Ok(vec![]);
                }
                if let Some(Frame::Seq { simple, .. }) = stack.last_mut() {
                    *simple = false;
                }
                done(&mut stack, &mut path);
            }
            Event::SequenceStart(..) | Event::MappingStart(..) => {
                if is_key {
                    return Ok(vec![]);
                }
                if let Some(Frame::Seq { n, simple, .. }) = stack.last_mut() {
                    *simple = false;
                    path.push(n.to_string());
                }
                stack.push(if matches!(ev, Event::MappingStart(..)) {
                    Frame::Map {
                        key: None,
                        seen: BTreeMap::new(),
                    }
                } else {
                    Frame::Seq {
                        n: 0,
                        items: vec![],
                        simple: true,
                        span: s..e,
                        block: text[s..].starts_with('-'),
                    }
                });
            }
            Event::SequenceEnd | Event::MappingEnd => {
                if let Some(Frame::Seq {
                    items,
                    simple: true,
                    span,
                    block,
                    ..
                }) = stack.pop()
                {
                    if let Some(Frame::Map {
                        key: Some((_, kline, _)), ..
                    }) = stack.last()
                    {
                        let end = if block { items.last().map_or(e, |i| i.1.end) } else { e };
                        let start = span.start;
                        let raw = text.get(start..end).unwrap_or("");
                        // Kommentare zwischen den Punkten gingen beim Ändern verloren.
                        let notes = raw.lines().skip(1).any(|l| l.trim_start().starts_with('#')) || raw.contains(" #");
                        out.push(Entry {
                            path: path.clone(),
                            kind: "list",
                            value: items.into_iter().map(|i| i.0).collect(),
                            line: *kline,
                            comment: comment(&lines, *kline, &["#"], false),
                            fixed: notes,
                            span: start..end,
                            style: if block { Style::Block } else { Style::Flow },
                        });
                    }
                }
                if matches!(stack.last(), Some(Frame::Seq { .. })) {
                    path.pop();
                }
                done(&mut stack, &mut path);
            }
            _ => {}
        }
    }
    Ok(out)
}

fn kend_plus(k: usize, i: usize) -> usize {
    k + i + 1
}

fn yaml_text(s: &str, style: Style) -> String {
    let double = || Value::from(s).to_string();
    if s.contains(['\n', '\r', '\t']) || s.chars().any(char::is_control) {
        return double();
    }
    match style {
        Style::Double => double(),
        Style::Single => format!("'{}'", s.replace('\'', "''")),
        _ => {
            let risky = s.is_empty()
                || s.trim() != s
                || s.contains(": ")
                || s.contains(" #")
                || s.ends_with(':')
                || s.starts_with([
                    '-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`', '~', '=',
                ])
                || (style == Style::Flow && s.contains([',', '[', ']', '{', '}']))
                || word(s).is_some()
                || ["null", "~"].contains(&s.to_lowercase().as_str())
                || s.starts_with(|c: char| c.is_ascii_digit() || c == '.' || c == '+');
            if risky {
                format!("'{}'", s.replace('\'', "''"))
            } else {
                s.to_string()
            }
        }
    }
}

// ---------- TOML ----------

fn toml(text: &str) -> Result<Vec<Entry>, Problem> {
    use toml_edit::{Item, Value as V};
    let doc = toml_edit::Document::parse(text).map_err(|e| {
        let line = e.span().map_or(1, |s| line_of(text, s.start));
        let l = text.lines().nth(line - 1).unwrap_or("");
        let m = e.message().to_lowercase();
        let (message, hint) = if m.contains("duplicate") {
            ("Dieser Schlüssel steht doppelt.", "Lösche eine der beiden Zeilen.")
        } else if !l.contains('=') && !l.trim_start().starts_with('[') {
            ("Hier fehlt ein Gleichheitszeichen.", "Eine Einstellung sieht so aus: name = wert")
        } else if l.matches('"').count() % 2 == 1 {
            (
                "Ein Anführungszeichen wurde nicht geschlossen.",
                "Texte stehen in TOML immer zwischen zwei Anführungszeichen.",
            )
        } else if m.contains("string values must be quoted")
            || l.split_once('=').is_some_and(|(_, v)| v.trim().starts_with(char::is_alphabetic))
        {
            ("Texte brauchen in TOML Anführungszeichen.", "Zum Beispiel: name = \"wert\"")
        } else {
            (
                "Diese Stelle ist kein gültiges TOML.",
                "Vergleiche die Zeile mit den Zeilen darüber.",
            )
        };
        Problem {
            line,
            message: message.into(),
            hint: Some(hint.into()),
        }
    })?;
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    fn value(v: &V) -> Option<(&'static str, Value)> {
        Some(match v {
            V::String(s) => ("text", s.value().as_str().into()),
            V::Integer(i) => ("number", (*i.value()).into()),
            V::Float(f) => ("number", serde_json::Number::from_f64(*f.value()).map(Value::Number)?),
            V::Boolean(b) => ("bool", (*b.value()).into()),
            V::Datetime(d) => ("text", d.value().to_string().into()),
            _ => return None,
        })
    }
    fn walk(text: &str, lines: &[&str], t: &dyn toml_edit::TableLike, path: &mut Vec<String>, out: &mut Vec<Entry>) {
        for (k, item) in t.iter() {
            path.push(k.to_string());
            match item {
                Item::Value(V::InlineTable(t)) => walk(text, lines, t, path, out),
                Item::Value(v) => {
                    let span = v.span().unwrap_or(0..0);
                    let line = line_of(text, span.start);
                    let raw = text.get(span.clone()).unwrap_or("");
                    let mut push = |kind, value, fixed| {
                        out.push(Entry {
                            path: path.clone(),
                            kind,
                            value,
                            line,
                            comment: comment(lines, line, &["#"], true),
                            fixed,
                            span: span.clone(),
                            style: if raw.starts_with('\'') {
                                Style::Single
                            } else if raw.contains('\n') {
                                Style::Block
                            } else {
                                Style::Double
                            },
                        });
                    };
                    if let V::Array(a) = v {
                        let items: Option<Vec<Value>> = a.iter().map(|v| value(v).map(|x| x.1)).collect();
                        let fixed = items.is_none() || raw.lines().any(|l| l.contains('#'));
                        push("list", items.unwrap_or_default().into(), fixed);
                    } else if let Some((kind, x)) = value(v) {
                        push(kind, x, matches!(v, V::Datetime(_)) || raw.contains('\n'));
                    }
                }
                Item::Table(t) => walk(text, lines, t, path, out),
                Item::ArrayOfTables(a) => {
                    for (i, t) in a.iter().enumerate() {
                        path.push(i.to_string());
                        walk(text, lines, t, path, out);
                        path.pop();
                    }
                }
                Item::None => {}
            }
            path.pop();
        }
    }
    walk(text, &lines, doc.as_table(), &mut Vec::new(), &mut out);
    out.sort_by_key(|e| e.span.start);
    Ok(out)
}

// ---------- JSON ----------

/// JSON mit Stellenangaben. Kommentare und ein Komma am Ende sind erlaubt, wie viele Mods sie schreiben.
struct Json<'a> {
    t: &'a str,
    i: usize,
    path: Vec<String>,
    lines: Vec<&'a str>,
    out: Vec<Entry>,
}

type Read<T> = Result<T, (usize, &'static str, &'static str)>;

impl<'a> Json<'a> {
    fn read(t: &'a str) -> Result<Vec<Entry>, Problem> {
        let mut j = Json {
            t,
            i: if t.starts_with('\u{feff}') { 3 } else { 0 },
            path: vec![],
            lines: t.lines().collect(),
            out: vec![],
        };
        let r = j.value(0).and_then(|_| {
            j.space()?;
            if j.i < t.len() {
                return Err((
                    j.i,
                    "Nach dem Ende steht noch etwas.",
                    "Prüfe die schließenden Klammern: Eine ist zu viel.",
                ));
            }
            Ok(())
        });
        match r {
            Ok(()) => Ok(j.out),
            Err((at, m, h)) => Err(Problem {
                line: line_of(t, at),
                message: m.into(),
                hint: Some(h.into()),
            }),
        }
    }

    fn rest(&self) -> &'a str {
        &self.t[self.i..]
    }

    fn space(&mut self) -> Read<()> {
        loop {
            let r = self.rest();
            self.i += r.len() - r.trim_start().len();
            let r = self.rest();
            if r.starts_with("//") {
                self.i += r.find('\n').unwrap_or(r.len());
            } else if r.starts_with("/*") {
                let e = r
                    .find("*/")
                    .ok_or((self.i, "Ein Kommentar wurde nicht beendet.", "Setze */ ans Ende des Kommentars."))?;
                self.i += e + 2;
            } else {
                return Ok(());
            }
        }
    }

    fn string(&mut self) -> Read<String> {
        let start = self.i;
        let open = (
            start,
            "Ein Anführungszeichen wurde nicht geschlossen.",
            "Setze am Ende des Textes ein \".",
        );
        let mut esc = false;
        for (k, c) in self.t[start + 1..].char_indices() {
            match c {
                '\n' => return Err(open),
                _ if esc => esc = false,
                '\\' => esc = true,
                '"' => {
                    self.i = start + 1 + k + 1;
                    return serde_json::from_str(&self.t[start..self.i]).map_err(|_| {
                        (
                            start,
                            "In diesem Text steht ein ungültiges Zeichen nach einem \\.",
                            "Ein einzelner \\ wird in JSON als \\\\ geschrieben.",
                        )
                    });
                }
                _ => {}
            }
        }
        Err(open)
    }

    /// Liefert einfache Werte zurück; Listen und Objekte tragen ihre Felder selbst ein.
    fn value(&mut self, depth: usize) -> Read<Option<(&'static str, Value)>> {
        if depth > 60 {
            return Err((self.i, "Die Datei ist zu tief verschachtelt.", "Bearbeite sie in der Textansicht."));
        }
        self.space()?;
        let start = self.i;
        match self.rest().chars().next() {
            Some('{') => {
                self.i += 1;
                loop {
                    self.space()?;
                    match self.rest().chars().next() {
                        Some('}') => {
                            self.i += 1;
                            return Ok(None);
                        }
                        Some('"') => {}
                        Some(_) => {
                            return Err((
                                self.i,
                                "Hier fehlt der Name einer Einstellung in Anführungszeichen.",
                                "Eine Einstellung sieht so aus: \"name\": wert",
                            ))
                        }
                        None => return Err((start, "Eine geschweifte Klammer { wurde nicht geschlossen.", "Setze am Ende ein }.")),
                    }
                    let kline = line_of(self.t, self.i);
                    let k = self.string()?;
                    self.space()?;
                    if !self.rest().starts_with(':') {
                        return Err((
                            self.i,
                            "Hier fehlt ein Doppelpunkt.",
                            "Eine Einstellung sieht so aus: \"name\": wert",
                        ));
                    }
                    self.i += 1;
                    self.space()?;
                    self.path.push(k);
                    let (vs, mark) = (self.i, self.out.len());
                    if let Some((kind, value)) = self.value(depth + 1)? {
                        let e = Entry {
                            path: self.path.clone(),
                            kind,
                            value,
                            line: kline,
                            comment: comment(&self.lines, kline, &["//"], false),
                            fixed: false,
                            span: vs..self.i,
                            style: if self.t[vs..self.i].contains('\n') {
                                Style::Block
                            } else {
                                Style::Double
                            },
                        };
                        self.out.truncate(mark);
                        self.out.push(e);
                    }
                    self.path.pop();
                    self.next('}')?;
                }
            }
            Some('[') => {
                self.i += 1;
                let (mut items, mut simple, mut n) = (Vec::new(), true, 0usize);
                loop {
                    self.space()?;
                    if self.rest().starts_with(']') {
                        self.i += 1;
                        let plain = !self.t[start..self.i].contains("//") && !self.t[start..self.i].contains("/*");
                        return Ok((simple && plain).then_some(("list", Value::Array(items))));
                    }
                    if self.rest().is_empty() {
                        return Err((start, "Eine eckige Klammer [ wurde nicht geschlossen.", "Setze am Ende ein ]."));
                    }
                    self.path.push(n.to_string());
                    match self.value(depth + 1)? {
                        Some((k, v)) if k != "list" => items.push(v),
                        _ => simple = false,
                    }
                    self.path.pop();
                    n += 1;
                    self.next(']')?;
                }
            }
            Some('"') => self.string().map(|s| Some(("text", s.into()))),
            Some(_) => {
                let r = self.rest();
                let n = r
                    .find(|c: char| !(c.is_ascii_alphanumeric() || "+-._".contains(c)))
                    .unwrap_or(r.len());
                let w = &r[..n];
                self.i += n;
                match w {
                    "true" => Ok(Some(("bool", true.into()))),
                    "false" => Ok(Some(("bool", false.into()))),
                    "null" => Ok(None),
                    _ => match serde_json::from_str::<Value>(w).ok().filter(Value::is_number) {
                        Some(v) => Ok(Some(("number", v))),
                        None => Err((
                            start,
                            "Dieser Wert ist nicht gültig.",
                            "Texte brauchen in JSON Anführungszeichen: \"wert\"",
                        )),
                    },
                }
            }
            None => Err((start, "Hier fehlt ein Wert.", "Die Datei hört mitten in einer Einstellung auf.")),
        }
    }

    fn next(&mut self, end: char) -> Read<()> {
        let before = self.i;
        self.space()?;
        let r = self.rest();
        if r.starts_with(',') {
            self.i += 1;
            Ok(())
        } else if r.starts_with(end) || r.is_empty() {
            Ok(())
        } else {
            Err((
                before,
                "Am Ende dieser Zeile fehlt ein Komma.",
                "Zwischen zwei Einstellungen steht in JSON immer ein Komma.",
            ))
        }
    }
}

// ---------- .properties ----------

fn props(text: &str) -> Vec<Entry> {
    let lines: Vec<&str> = text.lines().collect();
    let (mut out, mut at) = (Vec::new(), 0);
    for (i, full) in text.split_inclusive('\n').enumerate() {
        let start = at;
        at += full.len();
        let l = full.trim_end_matches(['\n', '\r']);
        let t = l.trim_start();
        let Some(eq) = l.find('=').filter(|_| !t.starts_with(['#', '!'])) else {
            continue;
        };
        let v = &l[eq + 1..];
        let lead = v.len() - v.trim_start().len();
        let v = v.trim();
        let (kind, value) = scalar(v, true, false);
        let from = start + eq + 1 + lead;
        out.push(Entry {
            path: vec![l[..eq].trim().to_string()],
            kind,
            value,
            line: i + 1,
            comment: comment(&lines, i + 1, &["#"], false),
            // Lange Werte über mehrere Zeilen.
            fixed: v.ends_with('\\'),
            span: from..from + v.len(),
            style: Style::Plain,
        });
    }
    out
}

// ---------- Ändern ----------

fn render(e: &Entry, f: Format, raw: &str, indent: &str, v: &Value, item: bool) -> Result<String, String> {
    let style = if item && e.style == Style::Block { Style::Plain } else { e.style };
    Ok(match v {
        Value::Bool(b) => {
            // `yes` bleibt `yes`/`no`.
            let pair = WORDS
                .iter()
                .find(|(t, x)| raw.eq_ignore_ascii_case(t) || raw.eq_ignore_ascii_case(x))
                .filter(|_| f == Format::Yaml);
            let w = pair.map_or(if *b { "true" } else { "false" }, |(t, x)| if *b { t } else { x });
            w.to_string()
        }
        Value::Number(n) => {
            let t = n.to_string();
            // Eine Kommazahl muss in TOML eine bleiben.
            if f == Format::Toml && raw.contains('.') && !t.contains(['.', 'e']) {
                format!("{t}.0")
            } else {
                t
            }
        }
        Value::String(s) => match f {
            Format::Yaml => yaml_text(s, style),
            Format::Toml if style == Style::Single && !s.contains(['\'', '\n']) => format!("'{s}'"),
            Format::Toml | Format::Json => v.to_string(),
            _ if s.contains(['\n', '\r']) => return Err("Der Wert darf keinen Zeilenumbruch enthalten.".into()),
            _ => s.clone(),
        },
        Value::Array(a) if !item => {
            let parts = a.iter().map(|x| render(e, f, "", indent, x, true)).collect::<Result<Vec<_>, _>>()?;
            if f == Format::Yaml && e.style == Style::Block && !parts.is_empty() {
                parts.join(&format!("\n{indent}- "))
            } else if e.style == Style::Block && f != Format::Yaml && !parts.is_empty() {
                let sep = format!(",\n{indent}  ");
                format!("[\n{indent}  {}\n{indent}]", parts.join(&sep))
            } else {
                format!("[{}]", parts.join(", "))
            }
        }
        _ => return Err("Diese Art von Wert geht hier nicht.".into()),
    })
}

/// Setzt Werte und liefert den neuen Text. Danach wird alles neu gelesen und verglichen: Kein anderer Wert darf sich ändern.
pub fn apply(text: &str, f: Format, changes: &[(Vec<String>, Value)]) -> Result<String, String> {
    let old = read(text, f).map_err(|p| format!("Zeile {}: {}", p.line, p.message))?.entries;
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for (path, v) in changes {
        let name = path.join(" › ");
        let e = old
            .iter()
            .find(|e| e.path == *path)
            .ok_or_else(|| format!("„{name}“ steht nicht mehr in der Datei."))?;
        if e.fixed {
            return Err(format!("„{name}“ lässt sich nur in der Textansicht ändern."));
        }
        let fits = match e.kind {
            "bool" => v.is_boolean(),
            "number" => v.is_number(),
            "text" => v.is_string(),
            _ => v
                .as_array()
                .is_some_and(|a| a.iter().all(|x| x.is_string() || x.is_number() || x.is_boolean())),
        };
        if !fits {
            return Err(format!("Der neue Wert für „{name}“ passt nicht."));
        }
        if e.value == *v {
            continue;
        }
        let start = text[..e.span.start].rfind('\n').map_or(0, |i| i + 1);
        let head = &text[start..e.span.start];
        let indent = " ".repeat(if f == Format::Yaml {
            head.chars().count()
        } else {
            head.len() - head.trim_start().len()
        });
        let mut new = render(e, f, &text[e.span.clone()], &indent, v, false)?;
        if f == Format::Yaml && e.kind == "list" && e.style == Style::Block && v.as_array().is_some_and(|a| !a.is_empty()) {
            new = format!("- {new}");
        }
        if e.style == Style::Missing {
            new = format!(" {new}");
        }
        edits.push((e.span.clone(), new));
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0.start));
    let mut out = text.to_string();
    for (r, n) in edits {
        out.replace_range(r, &n);
    }
    let fail = || "Diese Änderung ließ sich nicht sicher eintragen. Nimm dafür die Textansicht.".to_string();
    let new = read(&out, f).map_err(|_| fail())?.entries;
    let same = new.len() == old.len()
        && old.iter().zip(&new).all(|(a, b)| {
            let want = changes.iter().find(|c| c.0 == a.path).map_or(&a.value, |c| &c.1);
            a.path == b.path && (*want == b.value || want.as_f64().is_some_and(|x| b.value.as_f64() == Some(x)))
        });
    if same {
        Ok(out)
    } else {
        Err(fail())
    }
}

/// Gültig, aber verrutscht: Schlüssel, die durch die Einrückung plötzlich woanders dazugehören.
pub fn moved(old: &str, new: &str, f: Format) -> Vec<String> {
    let (Ok(a), Ok(b)) = (read(old, f), read(new, f)) else {
        return vec![];
    };
    let has = |d: &Doc, p: &[String]| d.entries.iter().any(|e| e.path == p);
    let mut out = Vec::new();
    for e in &a.entries {
        if has(&b, &e.path) {
            continue;
        }
        let hit = b
            .entries
            .iter()
            .find(|n| n.path.last() == e.path.last() && n.value == e.value && !has(&a, &n.path));
        if let Some(n) = hit {
            let place = |p: &[String]| {
                if p.len() > 1 {
                    format!("„{}“", p[..p.len() - 1].join(" › "))
                } else {
                    "zur obersten Ebene".into()
                }
            };
            out.push(format!(
                "Zeile {}: „{}“ gehört durch die Einrückung jetzt zu {} statt zu {}.",
                n.line,
                n.path.last().map_or("", String::as_str),
                place(&n.path),
                place(&e.path)
            ));
        }
        if out.len() >= 5 {
            break;
        }
    }
    out
}

pub fn to_json(d: &Doc) -> Value {
    json!(d.entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    const YML: &str = "# Kopf\n\n# Wie viele Leute\n# hinein dürfen\nmax-players: 20   # Plätze\nmotd: '&aHallo: Welt'\nleer:\nan: yes\nwelten:\n  # Liste\n  - world\n  - 'welt 2'\n  tief: 1\n";

    fn set(t: &str, f: Format, p: &[&str], v: Value) -> Result<String, String> {
        apply(t, f, &[(p.iter().map(ToString::to_string).collect(), v)])
    }

    fn get(t: &str, f: Format, p: &[&str]) -> Entry {
        read(t, f).unwrap().entries.into_iter().find(|e| e.path == p).unwrap()
    }

    #[test]
    fn yaml_values_change_in_place() {
        let t = "# Kopf\n\n# Wie viele Leute\n# hinein dürfen\nmax-players: 20   # Plätze\nmotd: '&aHallo: Wält'\nleer:\nan: yes\nliste:\n  - world\n  - 'welt 2'\nflach: [a, b]\nblock:\n  tief:\n    x: 1.5\n    text: |\n      zwei\n      Zeilen\n";
        let e = get(t, Format::Yaml, &["max-players"]);
        assert_eq!(
            (e.kind, e.value.as_u64(), e.comment.as_str(), e.line),
            ("number", Some(20), "Wie viele Leute\nhinein dürfen", 5)
        );
        assert!(get(t, Format::Yaml, &["block", "tief", "text"]).fixed);
        let n = set(t, Format::Yaml, &["max-players"], json!(40)).unwrap();
        assert_eq!(n, t.replace("20   #", "40   #"));
        assert!(set(t, Format::Yaml, &["motd"], json!("It's")).unwrap().contains("motd: 'It''s'\n"));
        assert!(set(t, Format::Yaml, &["leer"], json!("a: b")).unwrap().contains("leer: 'a: b'\n"));
        assert!(set(t, Format::Yaml, &["an"], json!(false)).unwrap().contains("an: no\n"));
        assert!(set(t, Format::Yaml, &["liste"], json!(["x", "&c", "5"]))
            .unwrap()
            .contains("liste:\n  - x\n  - '&c'\n  - '5'\nflach"));
        assert!(set(t, Format::Yaml, &["liste"], json!([])).unwrap().contains("liste:\n  []\nflach"));
        assert!(set(t, Format::Yaml, &["flach"], json!(["a,b"])).unwrap().contains("flach: ['a,b']"));
        assert!(set(t, Format::Yaml, &["block", "tief", "x"], json!(2))
            .unwrap()
            .contains("    x: 2\n"));
        assert!(set(t, Format::Yaml, &["an"], json!("text")).is_err(), "Art des Werts bleibt");
        assert!(set(t, Format::Yaml, &["gibts", "nicht"], json!(1)).is_err());
    }

    #[test]
    fn yaml_mistakes_are_explained_with_the_line() {
        let p = |t: &str| read(t, Format::Yaml).err().unwrap();
        let e = p("a:\n\tb: 1\n");
        assert_eq!(e.line, 2);
        assert!(e.message.contains("Tabulator"));
        let e = p("a:\n    b: 1\n  c: 2\n");
        assert_eq!(e.line, 3, "{e:?}");
        assert!(e.message.contains("falsch eingerückt") && e.hint.unwrap().contains("0 Leerzeichen"));
        assert!(p("a: 1\nb: \"offen\nc: 2\n").message.contains("Anführungszeichen"));
        let e = p("a: 1\nb: 2\na: 3\n");
        assert!(e.line == 3 && e.message.contains("Zeile 1"));
        let e = p("a: b: c\n");
        assert!(e.message.contains("Doppelpunkt"), "{e:?}");
        assert!(p(YML).line >= 13);
        let m = moved("a:\n  b: 1\n  c: 2\n", "a:\n  b: 1\nc: 2\n", Format::Yaml);
        assert_eq!(m.len(), 1);
        assert!(m[0].starts_with("Zeile 3: „c“ gehört"));
    }

    #[test]
    fn toml_and_json_and_properties() {
        let t = "# Port\nbind = \"0.0.0.0:25565\"\nrate = 1.0\n[servers]\nlobby = '127.0.0.1'\ntry = [\n  \"lobby\"\n]\n[[x]]\nn = 1\n";
        assert_eq!(get(t, Format::Toml, &["bind"]).comment, "Port");
        assert_eq!(get(t, Format::Toml, &["x", "0", "n"]).value, 1);
        assert!(set(t, Format::Toml, &["rate"], json!(2)).unwrap().contains("rate = 2.0\n"));
        assert!(set(t, Format::Toml, &["servers", "lobby"], json!("a\"b"))
            .unwrap()
            .contains("lobby = 'a\"b'"));
        assert!(set(t, Format::Toml, &["servers", "try"], json!(["a", "b"]))
            .unwrap()
            .contains("try = [\n  \"a\",\n  \"b\"\n]\n"));
        assert!(read("a = 1\nb = hallo\n", Format::Toml).err().unwrap().hint.unwrap().contains('"'));

        let j = "{\n  // Hinweis\n  \"an\": true,\n  \"t\": { \"n\": 3, \"l\": [1, 2], \"o\": [{ \"k\": \"v\" }] },\n}\n";
        assert_eq!(get(j, Format::Json, &["an"]).comment, "Hinweis");
        assert!(set(j, Format::Json, &["t", "o", "0", "k"], json!("ü\n"))
            .unwrap()
            .contains("\"k\": \"ü\\n\""));
        assert!(set(j, Format::Json, &["t", "l"], json!([3])).unwrap().contains("\"l\": [3]"));
        let e = read("{\n  \"a\": 1\n  \"b\": 2\n}", Format::Json).err().unwrap();
        assert!(e.line == 2 && e.message.contains("Komma"), "{e:?}");
        assert!(read("{\"a\": hallo}", Format::Json)
            .err()
            .unwrap()
            .hint
            .unwrap()
            .contains("Anführungszeichen"));

        let p = "#x\r\nmotd=Hallo = Welt\r\npvp=true\r\n";
        assert_eq!(
            set(p, Format::Properties, &["pvp"], json!(false)).unwrap(),
            "#x\r\nmotd=Hallo = Welt\r\npvp=false\r\n"
        );
        assert!(set(p, Format::Properties, &["motd"], json!("a\nb")).is_err());
    }

    /// Windows-Zeilenenden und Umlaute verschieben keine Stelle.
    #[test]
    fn positions_survive_windows_lines_and_umlauts() {
        let t = "ä: 'ö'\r\nb:\r\n  - ü\r\n  - x\r\nc: 1\r\n";
        assert_eq!(set(t, Format::Yaml, &["c"], json!(2)).unwrap(), t.replace("c: 1", "c: 2"));
        assert_eq!(get(t, Format::Yaml, &["b"]).value, json!(["ü", "x"]));
    }
}
