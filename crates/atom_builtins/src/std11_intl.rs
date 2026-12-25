use std::any::Any;

use atom_gc::Tracer;
use atom_objects::{BuiltinHost, BuiltinPayload, HeapCell, HostError, PropertyKey};
use atom_value::Value;

use crate::helpers::{key, set_ctor_prop, set_data_prop, set_fn, value_to_utf8};

#[derive(Debug)]
pub struct IntlData {
    pub locale: String,
    pub style: String,
    pub currency: Option<String>,
    pub min_frac: usize,
    pub max_frac: usize,
}

impl BuiltinPayload for IntlData {
    fn trace(&self, _tracer: &mut Tracer) {}
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn install_intl(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let obj_proto = host.intrinsics().object_proto;
    let intl = host.alloc_object(obj_proto)?;
    let guard = host.roots().pin(intl);

    set_fn(
        host,
        intl,
        "getCanonicalLocales",
        1,
        intl_get_canonical_locales,
    )?;
    set_fn(host, intl, "supportedValuesOf", 1, intl_supported_values_of)?;

    let nf_proto = host.alloc_object(obj_proto)?;
    let nfg = host.roots().pin(nf_proto);
    set_fn(host, nf_proto, "format", 1, nf_format)?;
    set_fn(host, nf_proto, "resolvedOptions", 0, intl_resolved_options)?;
    let nf_ctor = set_ctor_prop(host, intl, "NumberFormat", 0, nf_ctor, nf_proto)?;
    set_fn(
        host,
        nf_ctor,
        "supportedLocalesOf",
        1,
        intl_supported_locales_of,
    )?;
    drop(nfg);

    let dtf_proto = host.alloc_object(obj_proto)?;
    let dtfg = host.roots().pin(dtf_proto);
    set_fn(host, dtf_proto, "format", 1, dtf_format)?;
    set_fn(host, dtf_proto, "resolvedOptions", 0, intl_resolved_options)?;
    let dtf_ctor = set_ctor_prop(host, intl, "DateTimeFormat", 0, dtf_ctor, dtf_proto)?;
    set_fn(
        host,
        dtf_ctor,
        "supportedLocalesOf",
        1,
        intl_supported_locales_of,
    )?;
    drop(dtfg);

    let col_proto = host.alloc_object(obj_proto)?;
    let colg = host.roots().pin(col_proto);
    set_fn(host, col_proto, "compare", 2, col_compare)?;
    set_fn(host, col_proto, "resolvedOptions", 0, intl_resolved_options)?;
    let col_ctor = set_ctor_prop(host, intl, "Collator", 0, col_ctor, col_proto)?;
    set_fn(
        host,
        col_ctor,
        "supportedLocalesOf",
        1,
        intl_supported_locales_of,
    )?;
    drop(colg);

    let pr_proto = host.alloc_object(obj_proto)?;
    let prg = host.roots().pin(pr_proto);
    set_fn(host, pr_proto, "select", 1, pr_select)?;
    let _ = set_ctor_prop(host, intl, "PluralRules", 0, pr_ctor, pr_proto)?;
    drop(prg);

    let lf_proto = host.alloc_object(obj_proto)?;
    let lfg = host.roots().pin(lf_proto);
    set_fn(host, lf_proto, "format", 1, lf_format)?;
    let _ = set_ctor_prop(host, intl, "ListFormat", 0, lf_ctor, lf_proto)?;
    drop(lfg);

    let loc_proto = host.alloc_object(obj_proto)?;
    let locg = host.roots().pin(loc_proto);
    set_fn(host, loc_proto, "toString", 0, locale_to_string)?;
    let _ = set_ctor_prop(host, intl, "Locale", 1, locale_ctor, loc_proto)?;
    drop(locg);

    set_data_prop(host, global, "Intl", intl, true, false, true)?;
    drop(guard);
    Ok(())
}

fn canonicalize_locale(tag: &str) -> Result<String, HostError> {
    let trimmed = tag.trim();
    if trimmed.is_empty()
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(HostError::RangeError(format!(
            "Invalid language tag: {tag}"
        )));
    }
    let parts: Vec<&str> = trimmed.split(['-', '_']).collect();
    let mut out = Vec::with_capacity(parts.len());
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            out.push(part.to_ascii_lowercase());
        } else if part.len() == 2 {
            out.push(part.to_ascii_uppercase());
        } else if part.len() == 4 {
            let mut chars = part.chars();
            let first = chars.next().unwrap_or('a').to_ascii_uppercase();
            let rest: String = chars.map(|c| c.to_ascii_lowercase()).collect();
            out.push(format!("{first}{rest}"));
        } else {
            out.push(part.to_ascii_lowercase());
        }
    }
    Ok(out.join("-"))
}

fn resolve_locale(host: &mut dyn BuiltinHost, arg: Option<Value>) -> Result<String, HostError> {
    match arg {
        Some(v) if !v.is_undefined() => canonicalize_locale(&value_to_utf8(host, v)?),
        _ => Ok("en-US".to_string()),
    }
}

fn intl_get_canonical_locales(
    host: &mut dyn BuiltinHost,
    _t: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let arg = args.first().copied().unwrap_or(Value::UNDEFINED);
    if arg.is_undefined() {
        return host.alloc_array(0);
    }
    let loc = resolve_locale(host, Some(arg))?;
    let arr = host.alloc_array(1)?;
    let g = host.roots().pin(arr);
    let s = host.intern_utf8(&loc)?;
    host.set_property(arr, &key("0"), s)?;
    drop(g);
    Ok(arr)
}

fn intl_supported_locales_of(
    host: &mut dyn BuiltinHost,
    _t: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    intl_get_canonical_locales(host, Value::UNDEFINED, args)
}

fn intl_supported_values_of(
    host: &mut dyn BuiltinHost,
    _t: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let k = value_to_utf8(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let vals: &[&str] = match k.as_str() {
        "calendar" => &["gregory", "iso8601"],
        "collation" => &["default", "eor", "search"],
        "currency" => &["BRL", "EUR", "GBP", "JPY", "USD"],
        "numberingSystem" => &["latn"],
        "timeZone" => &["America/Sao_Paulo", "UTC"],
        "unit" => &["day", "hour", "millisecond", "minute", "second"],
        _ => return Err(HostError::RangeError(format!("Invalid key: {k}"))),
    };
    let arr = host.alloc_array(vals.len())?;
    let g = host.roots().pin(arr);
    for (i, &v) in vals.iter().enumerate() {
        let s = host.intern_utf8(v)?;
        host.set_property(arr, &PropertyKey::from_utf8(&i.to_string()), s)?;
    }
    drop(g);
    Ok(arr)
}

fn nf_ctor(host: &mut dyn BuiltinHost, _t: Value, args: &[Value]) -> Result<Value, HostError> {
    let locale = resolve_locale(host, args.first().copied())?;
    let mut style = "decimal".to_string();
    let mut currency = None;
    let mut min_frac = 0usize;
    let mut max_frac = 3usize;
    if let Some(opts) = args.get(1).copied().filter(|v| host.is_object(*v)) {
        let st = host.get_property(opts, &key("style"))?;
        if !st.is_undefined() {
            style = value_to_utf8(host, st)?;
        }
        let cur = host.get_property(opts, &key("currency"))?;
        if !cur.is_undefined() {
            currency = Some(value_to_utf8(host, cur)?);
        }
        let mf = host.get_property(opts, &key("minimumFractionDigits"))?;
        if !mf.is_undefined() {
            min_frac = host.to_number(mf)?.max(0.0) as usize;
        }
        let xf = host.get_property(opts, &key("maximumFractionDigits"))?;
        if !xf.is_undefined() {
            max_frac = host.to_number(xf)?.max(0.0) as usize;
        }
    }
    let nf_ctor_fn = host
        .get_property(host.global_object(), &key("Intl"))
        .and_then(|intl| host.get_property(intl, &key("NumberFormat")))
        .and_then(|c| host.get_property(c, &key("prototype")))
        .unwrap_or(host.intrinsics().object_proto);
    host.alloc_builtin(
        Box::new(IntlData {
            locale,
            style,
            currency,
            min_frac,
            max_frac,
        }),
        nf_ctor_fn,
    )
}

fn nf_format(host: &mut dyn BuiltinHost, this: Value, args: &[Value]) -> Result<Value, HostError> {
    let n = host.to_number(args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let (style, currency, min_frac, max_frac) = if let Some(id) = this.as_cell() {
        if let Some(HeapCell::Builtin(b)) = host.heap().get(id).map(|c| c.data()) {
            if let Some(d) = b.as_any().downcast_ref::<IntlData>() {
                (d.style.clone(), d.currency.clone(), d.min_frac, d.max_frac)
            } else {
                ("decimal".into(), None, 0, 3)
            }
        } else {
            ("decimal".into(), None, 0, 3)
        }
    } else {
        ("decimal".into(), None, 0, 3)
    };

    let val = if style == "percent" { n * 100.0 } else { n };
    let formatted = if val.fract() == 0.0 && min_frac == 0 {
        format!("{:.0}", val)
    } else {
        let prec = max_frac.max(min_frac).min(20);
        format!("{val:.prec$}")
    };
    let out = match style.as_str() {
        "percent" => format!("{formatted}%"),
        "currency" => format!(
            "{} {formatted}",
            currency.unwrap_or_else(|| "USD".to_string())
        ),
        _ => formatted,
    };
    host.intern_utf8(&out)
}

fn dtf_ctor(host: &mut dyn BuiltinHost, _t: Value, args: &[Value]) -> Result<Value, HostError> {
    let locale = resolve_locale(host, args.first().copied())?;
    let proto = host
        .get_property(host.global_object(), &key("Intl"))
        .and_then(|intl| host.get_property(intl, &key("DateTimeFormat")))
        .and_then(|c| host.get_property(c, &key("prototype")))
        .unwrap_or(host.intrinsics().object_proto);
    host.alloc_builtin(
        Box::new(IntlData {
            locale,
            style: "date".to_string(),
            currency: None,
            min_frac: 0,
            max_frac: 0,
        }),
        proto,
    )
}

fn dtf_format(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let arg = args.first().copied().unwrap_or(Value::UNDEFINED);
    let d_ctor = host.get_property(host.global_object(), &key("Date"))?;
    let date = if arg.is_undefined() {
        host.construct(d_ctor, &[], d_ctor)?
    } else if host.is_object(arg) {
        arg
    } else {
        host.construct(d_ctor, &[arg], d_ctor)?
    };
    let to_iso = host.get_property(date, &key("toISOString"))?;
    let iso_val = host.call(to_iso, date, &[])?;
    let iso = value_to_utf8(host, iso_val)?;
    let date_only = iso.split('T').next().unwrap_or(&iso);
    host.intern_utf8(date_only)
}

fn col_ctor(host: &mut dyn BuiltinHost, _t: Value, args: &[Value]) -> Result<Value, HostError> {
    let locale = resolve_locale(host, args.first().copied())?;
    let proto = host
        .get_property(host.global_object(), &key("Intl"))
        .and_then(|intl| host.get_property(intl, &key("Collator")))
        .and_then(|c| host.get_property(c, &key("prototype")))
        .unwrap_or(host.intrinsics().object_proto);
    host.alloc_builtin(
        Box::new(IntlData {
            locale,
            style: "sort".to_string(),
            currency: None,
            min_frac: 0,
            max_frac: 0,
        }),
        proto,
    )
}

fn col_compare(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let a = value_to_utf8(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let b = value_to_utf8(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let ord = match a.cmp(&b) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    };
    Ok(Value::from_i32(ord))
}

fn pr_ctor(host: &mut dyn BuiltinHost, _t: Value, args: &[Value]) -> Result<Value, HostError> {
    let locale = resolve_locale(host, args.first().copied())?;
    let proto = host
        .get_property(host.global_object(), &key("Intl"))
        .and_then(|intl| host.get_property(intl, &key("PluralRules")))
        .and_then(|c| host.get_property(c, &key("prototype")))
        .unwrap_or(host.intrinsics().object_proto);
    host.alloc_builtin(
        Box::new(IntlData {
            locale,
            style: "cardinal".to_string(),
            currency: None,
            min_frac: 0,
            max_frac: 0,
        }),
        proto,
    )
}

fn pr_select(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    let n = host.to_number(args.first().copied().unwrap_or(Value::UNDEFINED))?;
    host.intern_utf8(if n == 1.0 { "one" } else { "other" })
}

fn lf_ctor(host: &mut dyn BuiltinHost, _t: Value, args: &[Value]) -> Result<Value, HostError> {
    let locale = resolve_locale(host, args.first().copied())?;
    let proto = host
        .get_property(host.global_object(), &key("Intl"))
        .and_then(|intl| host.get_property(intl, &key("ListFormat")))
        .and_then(|c| host.get_property(c, &key("prototype")))
        .unwrap_or(host.intrinsics().object_proto);
    host.alloc_builtin(
        Box::new(IntlData {
            locale,
            style: "conjunction".to_string(),
            currency: None,
            min_frac: 0,
            max_frac: 0,
        }),
        proto,
    )
}

fn lf_format(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    let list = args.first().copied().unwrap_or(Value::UNDEFINED);
    let len_v = host.get_property(list, &key("length"))?;
    let len = crate::helpers::to_length(host, len_v)?;
    let mut parts = Vec::with_capacity(len);
    for i in 0..len {
        let item = host.get_property(list, &PropertyKey::from_utf8(&i.to_string()))?;
        parts.push(value_to_utf8(host, item)?);
    }
    let out = match parts.len() {
        0 => String::new(),
        1 => parts[0].clone(),
        2 => format!("{} and {}", parts[0], parts[1]),
        _ => format!(
            "{}, and {}",
            parts[..parts.len() - 1].join(", "),
            parts[parts.len() - 1]
        ),
    };
    host.intern_utf8(&out)
}

fn locale_ctor(host: &mut dyn BuiltinHost, _t: Value, args: &[Value]) -> Result<Value, HostError> {
    let tag = canonicalize_locale(&value_to_utf8(
        host,
        args.first().copied().unwrap_or(Value::UNDEFINED),
    )?)?;
    let obj = host.alloc_builtin(
        Box::new(IntlData {
            locale: tag.clone(),
            style: String::new(),
            currency: None,
            min_frac: 0,
            max_frac: 0,
        }),
        host.intrinsics().object_proto,
    )?;
    let g = host.roots().pin(obj);
    let lang = tag.split('-').next().unwrap_or(&tag);
    let base_s = host.intern_utf8(&tag)?;
    let lang_s = host.intern_utf8(lang)?;
    set_data_prop(host, obj, "baseName", base_s, false, true, true)?;
    set_data_prop(host, obj, "language", lang_s, false, true, true)?;
    set_fn(host, obj, "toString", 0, locale_to_string)?;
    drop(g);
    Ok(obj)
}

fn locale_to_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let id = this
        .as_cell()
        .ok_or_else(|| HostError::TypeError("Expected Intl.Locale".to_string()))?;
    let loc = {
        let c = host
            .heap()
            .get(id)
            .ok_or_else(|| HostError::TypeError("Expected Intl.Locale".to_string()))?;
        let HeapCell::Builtin(b) = c.data() else {
            return Err(HostError::TypeError("Expected Intl.Locale".to_string()));
        };
        b.as_any()
            .downcast_ref::<IntlData>()
            .map(|d| d.locale.clone())
            .unwrap_or_default()
    };
    host.intern_utf8(&loc)
}

fn intl_resolved_options(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let out = host.alloc_object(host.intrinsics().object_proto)?;
    let g = host.roots().pin(out);
    let data = if let Some(id) = this.as_cell() {
        if let Some(HeapCell::Builtin(b)) = host.heap().get(id).map(|c| c.data()) {
            b.as_any()
                .downcast_ref::<IntlData>()
                .map(|d| (d.locale.clone(), d.style.clone()))
        } else {
            None
        }
    } else {
        None
    };
    if let Some((loc, st)) = data {
        let loc_v = host.intern_utf8(&loc)?;
        let st_v = host.intern_utf8(&st)?;
        set_data_prop(host, out, "locale", loc_v, true, true, true)?;
        set_data_prop(host, out, "style", st_v, true, true, true)?;
    }
    drop(g);
    Ok(out)
}
