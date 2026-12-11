// JSON の値を PowerShell と同じように読む部品（真偽の見方・文字にする形・大文字小文字を区別しない項目名）と、
// 要求の値を型どおりに読むもの（owned-web-core.ps1 の ConvertTo-StrictInt・ConvertTo-StrictBool）

use crate::server::ApiError;
use serde_json::{Map, Value};

/// PowerShell の if ($x) の見方：null・false・0・空の文字・空の並びは偽。並びが 1 つだけなら、その中身で決まる
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => match a.len() {
            0 => false,
            1 => truthy(&a[0]),
            _ => true,
        },
        Value::Object(_) => true,
    }
}

/// PowerShell の [string]$x（null は空。真偽は True・False。並びは空白でつなぐ）
pub fn ps_string(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(ps_string).collect::<Vec<_>>().join(" "),
        Value::Object(_) => "System.Management.Automation.PSCustomObject".into(),
    }
}

/// 項目を名前で引く（PowerShell と同じく大文字小文字を区別しない）
pub fn get_ci<'a>(o: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    o.get(name)
        .or_else(|| o.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v))
}

/// 項目を名前で引いて書き換える（大文字小文字を区別しない）
pub fn get_ci_mut<'a>(o: &'a mut Map<String, Value>, name: &str) -> Option<&'a mut Value> {
    let key = if o.contains_key(name) {
        name.to_string()
    } else {
        o.keys().find(|k| k.eq_ignore_ascii_case(name))?.clone()
    };
    o.get_mut(&key)
}

/// 項目を外す（大文字小文字を区別しない。PSObject.Properties.Remove と同じ。ほかの項目の順は変えない）
pub fn remove_ci(o: &mut Map<String, Value>, name: &str) {
    let keys: Vec<String> = o.keys().filter(|k| k.eq_ignore_ascii_case(name)).cloned().collect();
    for k in keys {
        o.shift_remove(&k);
    }
}

/// 項目を書く。同じ名前（大文字小文字を区別しない）があればその場所の値を変え、なければ後ろに足す
pub fn set_ci(o: &mut Map<String, Value>, name: &str, value: Value) {
    let key = o.keys().find(|k| k.eq_ignore_ascii_case(name)).cloned();
    o.insert(key.unwrap_or_else(|| name.to_string()), value);
}

/// 値を文字の並びとして読む（@($x | ForEach-Object …) のように、並びでなければ 1 つの並びとみなす）
pub fn items(v: &Value) -> Vec<&Value> {
    match v {
        Value::Array(a) => a.iter().collect(),
        other => vec![other],
    }
}

/// 整数。JSON の整数か、数字だけの文字。ほかは断る
pub fn strict_int(v: Option<&Value>, name: &str) -> Result<i32, ApiError> {
    let bad = || ApiError::User(format!("送られた {name} が整数ではありません。"));
    match v {
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                return i32::try_from(i).map_err(|_| bad());
            }
            match n.as_f64() {
                Some(f) if f.trunc() == f && f.abs() < 2_147_483_648.0 => Ok(f as i32),
                _ => Err(bad()),
            }
        }
        Some(Value::String(s)) => {
            let t = s.trim();
            let digits = t.strip_prefix('-').unwrap_or(t);
            if (1..=9).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) {
                t.parse().map_err(|_| bad())
            } else {
                Err(bad())
            }
        }
        _ => Err(bad()),
    }
}

/// 真偽。JSON の true・false だけ。ないとき（null）は default（None なら断る）
pub fn strict_bool(v: Option<&Value>, name: &str, default: Option<bool>) -> Result<bool, ApiError> {
    match (v, default) {
        (Some(Value::Bool(b)), _) => Ok(*b),
        (None | Some(Value::Null), Some(d)) => Ok(d),
        _ => Err(ApiError::User(format!("送られた {name} が真偽（true / false）ではありません。"))),
    }
}

/// .NET の [IO.Path]::IsPathRooted：\ か / で始まる、または 2 文字目が :（C:\… や C:…）
pub fn is_path_rooted(p: &str) -> bool {
    let mut c = p.chars();
    matches!((c.next(), c.next()), (Some('\\' | '/'), _) | (Some(_), Some(':')))
}

/// OrdinalIgnoreCase で比べるための形（1 文字ずつ大文字に。2 文字以上になるもの ß などはそのまま）
pub fn fold_ordinal(s: &str) -> String {
    s.chars()
        .map(|c| {
            let mut u = c.to_uppercase();
            if u.len() == 1 { u.next().unwrap_or(c) } else { c }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn powershell_like() {
        assert!(!truthy(&json!(0)));
        assert!(!truthy(&json!([])));
        assert!(!truthy(&json!([""])));
        assert!(truthy(&json!(["", ""])));
        assert!(truthy(&json!("false")));
        assert_eq!(ps_string(&json!(true)), "True");
        assert_eq!(ps_string(&json!(3)), "3");
        let mut o = json!({ "Depth": 3, "x": 1 }).as_object().unwrap().clone();
        assert_eq!(get_ci(&o, "depth"), Some(&json!(3)));
        set_ci(&mut o, "depth", json!(4));
        set_ci(&mut o, "New", json!(1));
        assert_eq!(serde_json::to_string(&o).unwrap(), r#"{"Depth":4,"x":1,"New":1}"#);
    }

    #[test]
    fn strict() {
        assert_eq!(strict_int(Some(&json!(3)), "n").unwrap(), 3);
        assert_eq!(strict_int(Some(&json!(3.0)), "n").unwrap(), 3);
        assert_eq!(strict_int(Some(&json!(" -12 ")), "n").unwrap(), -12);
        assert!(strict_int(Some(&json!(3.5)), "n").is_err());
        assert!(strict_int(Some(&json!("1234567890")), "n").is_err());
        assert!(strict_int(None, "n").is_err());
        assert!(strict_bool(Some(&json!("false")), "b", None).is_err());
        assert!(strict_bool(None, "b", Some(true)).unwrap());
        assert!(!strict_bool(Some(&json!(false)), "b", None).unwrap());
    }

    #[test]
    fn paths_and_case() {
        assert!(is_path_rooted(r"C:\架空"));
        assert!(is_path_rooted(r"\\server\x"));
        assert!(is_path_rooted("C:x"));
        assert!(!is_path_rooted(r"架空\x"));
        assert!(!is_path_rooted(r".\Bookmarks"));
        assert_eq!(fold_ordinal("abcß"), "ABCß");
    }
}
