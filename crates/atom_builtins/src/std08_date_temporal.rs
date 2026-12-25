use std::any::Any;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use atom_gc::Tracer;
use atom_objects::{BuiltinHost, BuiltinPayload, HeapCell, HostError};
use atom_value::{CellId, Value};

use crate::helpers::{set_ctor_prop, set_data_prop, set_fn, to_integer_or_infinity, value_to_utf8};

const MS_PER_DAY: i64 = 86_400_000;
const MAX_TIME_MS: f64 = 8.64e15;

#[derive(Debug)]
pub struct DateData {
    pub time_ms: f64,
}

impl BuiltinPayload for DateData {
    fn trace(&self, _tracer: &mut Tracer) {}
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Debug, Clone)]
pub struct TemporalData {
    pub kind: &'static str,
    pub epoch_ns: i128,
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub millisecond: u16,
    pub tz: String,
}

impl BuiltinPayload for TemporalData {
    fn trace(&self, _tracer: &mut Tracer) {}
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn install_date_temporal(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    install_date(host)?;
    install_temporal(host)?;
    Ok(())
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}

/// Retorna o deslocamento do fuso horário local em minutos (ex.: `-180` para UTC-3),
/// seguindo `TZ` ou o fuso do Windows via `tzutil /g` em cache.
pub fn local_tz_offset_minutes() -> i32 {
    static CACHED: OnceLock<i32> = OnceLock::new();
    if let Ok(tz) = std::env::var("TZ") {
        if let Some(off) = parse_tz_offset(&tz) {
            return off;
        }
    }
    *CACHED.get_or_init(|| {
        #[cfg(target_os = "windows")]
        {
            if let Ok(out) = std::process::Command::new("tzutil").arg("/g").output() {
                if out.status.success() {
                    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if let Some(off) = windows_tz_offset(&name) {
                        return off;
                    }
                }
            }
        }
        0
    })
}

fn parse_tz_offset(tz: &str) -> Option<i32> {
    let s = tz.trim();
    if s == "UTC" || s == "GMT" || s == "Z" {
        return Some(0);
    }
    if s.eq_ignore_ascii_case("America/Sao_Paulo") || s.eq_ignore_ascii_case("BRT") {
        return Some(-180);
    }
    if let Some(rest) = s.strip_prefix("UTC").or_else(|| s.strip_prefix("GMT")) {
        return parse_hhmm_offset(rest);
    }
    parse_hhmm_offset(s)
}

fn parse_hhmm_offset(s: &str) -> Option<i32> {
    let (sign, rest) = if let Some(r) = s.strip_prefix('+') {
        (1, r)
    } else {
        let r = s.strip_prefix('-')?;
        (-1, r)
    };
    let (h_str, m_str) = rest.split_once(':').unwrap_or((rest, "0"));
    let h: i32 = h_str.parse().ok()?;
    let m: i32 = m_str.parse().ok()?;
    Some(sign * (h * 60 + m))
}

#[cfg(target_os = "windows")]
fn windows_tz_offset(name: &str) -> Option<i32> {
    match name {
        "UTC" | "GMT Standard Time" | "Greenwich Standard Time" => Some(0),
        "E. South America Standard Time" | "Bahia Standard Time" | "Argentina Standard Time" => {
            Some(-180)
        }
        "Eastern Standard Time" => Some(-300),
        "Central Standard Time" => Some(-360),
        "Mountain Standard Time" => Some(-420),
        "Pacific Standard Time" => Some(-480),
        "W. Europe Standard Time" | "Central Europe Standard Time" | "Romance Standard Time" => {
            Some(60)
        }
        "Tokyo Standard Time" => Some(540),
        "China Standard Time" => Some(480),
        "India Standard Time" => Some(330),
        _ => None,
    }
}

/// Algoritmo civil-from-days (Howard Hinnant): dias desde 1970-01-01 -> (ano, mês 1..12, dia 1..31).
fn civil_from_days(z: i64) -> (i32, u8, u8) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + i64::from(m <= 2)) as i32;
    (year, m as u8, d as u8)
}

/// Algoritmo days-from-civil: (ano, mês 1..12, dia 1..31) -> dias desde 1970-01-01.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m_adj = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * m_adj + 2) / 5 + (d as u64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

#[derive(Debug, Clone, Copy)]
struct DateParts {
    year: i32,
    month: u8,   // 0..11
    day: u8,     // 1..31
    weekday: u8, // 0=Dom..6=Sab
    hour: u8,
    minute: u8,
    second: u8,
    ms: u16,
}

fn decompose_ms(ms_f: f64) -> Option<DateParts> {
    if !ms_f.is_finite() || ms_f.abs() > MAX_TIME_MS {
        return None;
    }
    let ms = ms_f.trunc() as i64;
    let days = ms.div_euclid(MS_PER_DAY);
    let tod = ms.rem_euclid(MS_PER_DAY);
    let (year, m1, day) = civil_from_days(days);
    let weekday = (days + 4).rem_euclid(7) as u8;
    let hour = (tod / 3_600_000) as u8;
    let minute = ((tod % 3_600_000) / 60_000) as u8;
    let second = ((tod % 60_000) / 1_000) as u8;
    let millis = (tod % 1_000) as u16;
    Some(DateParts {
        year,
        month: m1 - 1,
        day,
        weekday,
        hour,
        minute,
        second,
        ms: millis,
    })
}

fn make_time_ms(y: i64, m0: i64, d: i64, h: i64, min: i64, s: i64, ms: i64) -> f64 {
    let ym = y + m0.div_euclid(12);
    let mn = m0.rem_euclid(12) + 1;
    let days = days_from_civil(ym, mn, 1) + (d - 1);
    let total = (days * MS_PER_DAY) + h * 3_600_000 + min * 60_000 + s * 1_000 + ms;
    let f = total as f64;
    if f.abs() > MAX_TIME_MS { f64::NAN } else { f }
}

pub fn parse_iso_date(s: &str) -> f64 {
    let s = s.trim();
    if let Ok(ms) = s.parse::<f64>() {
        if ms.is_finite() && s.bytes().all(|b| b.is_ascii_digit() || b == b'-') && s.len() > 4 {
            return ms;
        }
    }
    let (date_part, rest) = s
        .split_once('T')
        .or_else(|| s.split_once(' '))
        .unwrap_or((s, ""));
    let d_parts: Vec<&str> = date_part.split('-').collect();
    if d_parts.is_empty() {
        return f64::NAN;
    }
    let Ok(y) = d_parts[0].parse::<i64>() else {
        return f64::NAN;
    };
    let m0 = d_parts
        .get(1)
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(1)
        - 1;
    let d = d_parts
        .get(2)
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(1);
    if rest.is_empty() {
        return make_time_ms(y, m0, d, 0, 0, 0, 0);
    }
    let (time_part, tz_off_min) = if let Some(t) = rest.strip_suffix('Z') {
        (t, 0i64)
    } else if let Some(idx) = rest.rfind(['+', '-']) {
        let off = parse_hhmm_offset(&rest[idx..]).unwrap_or(0) as i64;
        (&rest[..idx], off)
    } else {
        (rest, i64::from(local_tz_offset_minutes()))
    };
    let (hms, ms_str) = time_part.split_once('.').unwrap_or((time_part, "0"));
    let t_parts: Vec<&str> = hms.split(':').collect();
    let h = t_parts
        .first()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    let min = t_parts
        .get(1)
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    let sec = t_parts
        .get(2)
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    let ms = ms_str.chars().take(3).collect::<String>();
    let ms_padded = format!("{ms:0<3}");
    let millis = ms_padded.parse::<i64>().unwrap_or(0);
    make_time_ms(y, m0, d, h, min, sec, millis) - (tz_off_min as f64) * 60_000.0
}

fn install_date(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let date_proto = host.intrinsics().date_proto;

    set_fn(host, date_proto, "getTime", 0, date_get_time)?;
    set_fn(host, date_proto, "valueOf", 0, date_get_time)?;
    set_fn(
        host,
        date_proto,
        "getUTCFullYear",
        0,
        date_get_utc_full_year,
    )?;
    set_fn(host, date_proto, "getUTCMonth", 0, date_get_utc_month)?;
    set_fn(host, date_proto, "getUTCDate", 0, date_get_utc_date)?;
    set_fn(host, date_proto, "getUTCDay", 0, date_get_utc_day)?;
    set_fn(host, date_proto, "getUTCHours", 0, date_get_utc_hours)?;
    set_fn(host, date_proto, "getUTCMinutes", 0, date_get_utc_minutes)?;
    set_fn(host, date_proto, "getUTCSeconds", 0, date_get_utc_seconds)?;
    set_fn(host, date_proto, "getUTCMilliseconds", 0, date_get_utc_ms)?;
    set_fn(host, date_proto, "getFullYear", 0, date_get_full_year)?;
    set_fn(host, date_proto, "getMonth", 0, date_get_month)?;
    set_fn(host, date_proto, "getDate", 0, date_get_date)?;
    set_fn(host, date_proto, "getDay", 0, date_get_day)?;
    set_fn(host, date_proto, "getHours", 0, date_get_hours)?;
    set_fn(host, date_proto, "getMinutes", 0, date_get_minutes)?;
    set_fn(host, date_proto, "getSeconds", 0, date_get_seconds)?;
    set_fn(host, date_proto, "getMilliseconds", 0, date_get_ms)?;
    set_fn(host, date_proto, "getTimezoneOffset", 0, date_get_tz_offset)?;
    set_fn(host, date_proto, "setTime", 1, date_set_time)?;
    set_fn(host, date_proto, "toISOString", 0, date_to_iso_string)?;
    set_fn(host, date_proto, "toUTCString", 0, date_to_utc_string)?;
    set_fn(host, date_proto, "toJSON", 1, date_to_iso_string)?;
    set_fn(host, date_proto, "toString", 0, date_to_string)?;

    let ctor = set_ctor_prop(host, global, "Date", 7, date_ctor, date_proto)?;
    let guard = host.roots().pin(ctor);
    set_fn(host, ctor, "now", 0, date_now)?;
    set_fn(host, ctor, "parse", 1, date_parse)?;
    set_fn(host, ctor, "UTC", 7, date_utc)?;
    drop(guard);
    Ok(())
}

fn date_id(host: &dyn BuiltinHost, this: Value) -> Result<CellId, HostError> {
    let id = this
        .as_cell()
        .ok_or_else(|| HostError::TypeError("Expected a Date".to_string()))?;
    match host.heap().get(id).map(|c| c.data()) {
        Some(HeapCell::Builtin(b)) if b.as_any().is::<DateData>() => Ok(id),
        _ => Err(HostError::TypeError("Expected a Date".to_string())),
    }
}

fn read_date_ms(host: &dyn BuiltinHost, this: Value) -> Result<f64, HostError> {
    let id = date_id(host, this)?;
    let cell = host.heap().get(id).expect("alive");
    let HeapCell::Builtin(b) = cell.data() else {
        unreachable!()
    };
    Ok(b.as_any()
        .downcast_ref::<DateData>()
        .expect("DateData")
        .time_ms)
}

fn date_ctor(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    let ms = if args.is_empty() {
        now_ms()
    } else if args.len() == 1 {
        if crate::helpers::is_string_value(host, args[0]) {
            parse_iso_date(&value_to_utf8(host, args[0])?)
        } else {
            let n = host.to_number(args[0])?;
            if n.is_finite() && n.abs() <= MAX_TIME_MS {
                n.trunc()
            } else {
                f64::NAN
            }
        }
    } else {
        let y = to_integer_or_infinity(host, args[0])? as i64;
        let y = if (0..=99).contains(&y) { 1900 + y } else { y };
        let m = to_integer_or_infinity(host, args[1])? as i64;
        let d = args
            .get(2)
            .map(|&v| to_integer_or_infinity(host, v))
            .transpose()?
            .unwrap_or(1.0) as i64;
        let h = args
            .get(3)
            .map(|&v| to_integer_or_infinity(host, v))
            .transpose()?
            .unwrap_or(0.0) as i64;
        let min = args
            .get(4)
            .map(|&v| to_integer_or_infinity(host, v))
            .transpose()?
            .unwrap_or(0.0) as i64;
        let s = args
            .get(5)
            .map(|&v| to_integer_or_infinity(host, v))
            .transpose()?
            .unwrap_or(0.0) as i64;
        let ms = args
            .get(6)
            .map(|&v| to_integer_or_infinity(host, v))
            .transpose()?
            .unwrap_or(0.0) as i64;
        make_time_ms(y, m, d, h, min, s, ms) - f64::from(local_tz_offset_minutes()) * 60_000.0
    };
    let proto = host.intrinsics().date_proto;
    host.alloc_builtin(Box::new(DateData { time_ms: ms }), proto)
}

fn date_now(
    _host: &mut dyn BuiltinHost,
    _this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    Ok(Value::from_f64(now_ms()))
}

fn date_parse(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let s = value_to_utf8(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    Ok(Value::from_f64(parse_iso_date(&s)))
}

fn date_utc(host: &mut dyn BuiltinHost, _this: Value, args: &[Value]) -> Result<Value, HostError> {
    if args.is_empty() {
        return Ok(Value::from_f64(f64::NAN));
    }
    let y = to_integer_or_infinity(host, args[0])? as i64;
    let y = if (0..=99).contains(&y) { 1900 + y } else { y };
    let m = args
        .get(1)
        .map(|&v| to_integer_or_infinity(host, v))
        .transpose()?
        .unwrap_or(0.0) as i64;
    let d = args
        .get(2)
        .map(|&v| to_integer_or_infinity(host, v))
        .transpose()?
        .unwrap_or(1.0) as i64;
    let h = args
        .get(3)
        .map(|&v| to_integer_or_infinity(host, v))
        .transpose()?
        .unwrap_or(0.0) as i64;
    let min = args
        .get(4)
        .map(|&v| to_integer_or_infinity(host, v))
        .transpose()?
        .unwrap_or(0.0) as i64;
    let s = args
        .get(5)
        .map(|&v| to_integer_or_infinity(host, v))
        .transpose()?
        .unwrap_or(0.0) as i64;
    let ms = args
        .get(6)
        .map(|&v| to_integer_or_infinity(host, v))
        .transpose()?
        .unwrap_or(0.0) as i64;
    Ok(Value::from_f64(make_time_ms(y, m, d, h, min, s, ms)))
}

fn date_get_time(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    Ok(Value::from_f64(read_date_ms(host, this)?))
}

fn date_set_time(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let n = host.to_number(args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let ms = if n.is_finite() && n.abs() <= MAX_TIME_MS {
        n.trunc()
    } else {
        f64::NAN
    };
    let id = date_id(host, this)?;
    let cell = host.heap_mut().get_mut(id).expect("alive");
    if let HeapCell::Builtin(b) = cell.data_mut() {
        b.as_any_mut()
            .downcast_mut::<DateData>()
            .expect("DateData")
            .time_ms = ms;
    }
    Ok(Value::from_f64(ms))
}

fn date_get_tz_offset(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let ms = read_date_ms(host, this)?;
    if ms.is_nan() {
        return Ok(Value::from_f64(f64::NAN));
    }
    Ok(Value::from_i32(-local_tz_offset_minutes()))
}

macro_rules! date_getter {
    ($name:ident, $local:expr, $field:ident) => {
        fn $name(
            host: &mut dyn BuiltinHost,
            this: Value,
            _args: &[Value],
        ) -> Result<Value, HostError> {
            let mut ms = read_date_ms(host, this)?;
            if $local && ms.is_finite() {
                ms += f64::from(local_tz_offset_minutes()) * 60_000.0;
            }
            let Some(p) = decompose_ms(ms) else {
                return Ok(Value::from_f64(f64::NAN));
            };
            Ok(Value::from_f64(f64::from(p.$field)))
        }
    };
}

date_getter!(date_get_utc_full_year, false, year);
date_getter!(date_get_utc_month, false, month);
date_getter!(date_get_utc_date, false, day);
date_getter!(date_get_utc_day, false, weekday);
date_getter!(date_get_utc_hours, false, hour);
date_getter!(date_get_utc_minutes, false, minute);
date_getter!(date_get_utc_seconds, false, second);
date_getter!(date_get_utc_ms, false, ms);

date_getter!(date_get_full_year, true, year);
date_getter!(date_get_month, true, month);
date_getter!(date_get_date, true, day);
date_getter!(date_get_day, true, weekday);
date_getter!(date_get_hours, true, hour);
date_getter!(date_get_minutes, true, minute);
date_getter!(date_get_seconds, true, second);
date_getter!(date_get_ms, true, ms);

fn date_to_iso_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let ms = read_date_ms(host, this)?;
    let Some(p) = decompose_ms(ms) else {
        return Err(HostError::RangeError("Invalid time value".to_string()));
    };
    let s = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        p.year,
        p.month + 1,
        p.day,
        p.hour,
        p.minute,
        p.second,
        p.ms
    );
    host.intern_utf8(&s)
}

fn date_to_utc_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let ms = read_date_ms(host, this)?;
    let Some(p) = decompose_ms(ms) else {
        return host.intern_utf8("Invalid Date");
    };
    let days = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let s = format!(
        "{}, {:02} {} {:04} {:02}:{:02}:{:02} GMT",
        days[p.weekday as usize],
        p.day,
        months[p.month as usize],
        p.year,
        p.hour,
        p.minute,
        p.second
    );
    host.intern_utf8(&s)
}

fn date_to_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let ms = read_date_ms(host, this)?;
    if ms.is_nan() {
        return host.intern_utf8("Invalid Date");
    }
    date_to_utc_string(host, this, &[])
}

fn install_temporal(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let obj_proto = host.intrinsics().object_proto;
    let temporal = host.alloc_object(obj_proto)?;
    let guard = host.roots().pin(temporal);

    let now = host.alloc_object(obj_proto)?;
    let ng = host.roots().pin(now);
    set_fn(host, now, "instant", 0, temporal_now_instant)?;
    set_fn(host, now, "plainDateISO", 0, temporal_now_plain_date_iso)?;
    set_fn(
        host,
        now,
        "plainDateTimeISO",
        0,
        temporal_now_plain_datetime_iso,
    )?;
    set_fn(host, now, "timeZoneId", 0, temporal_now_tz_id)?;
    set_data_prop(host, temporal, "Now", now, true, false, true)?;
    drop(ng);

    let pd_proto = host.alloc_object(obj_proto)?;
    let pdg = host.roots().pin(pd_proto);
    set_fn(host, pd_proto, "toString", 0, temporal_to_string)?;
    let pd_ctor = set_ctor_prop(
        host,
        temporal,
        "PlainDate",
        3,
        temporal_plain_date_ctor,
        pd_proto,
    )?;
    set_fn(host, pd_ctor, "from", 1, temporal_plain_date_from)?;
    drop(pdg);

    let inst_proto = host.alloc_object(obj_proto)?;
    let ig = host.roots().pin(inst_proto);
    set_fn(host, inst_proto, "toString", 0, temporal_to_string)?;
    let inst_ctor = set_ctor_prop(
        host,
        temporal,
        "Instant",
        1,
        temporal_instant_ctor,
        inst_proto,
    )?;
    set_fn(host, inst_ctor, "from", 1, temporal_instant_from)?;
    drop(ig);

    set_data_prop(host, global, "Temporal", temporal, true, false, true)?;
    drop(guard);
    Ok(())
}

fn temporal_now_tz_id(
    host: &mut dyn BuiltinHost,
    _this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    host.intern_utf8("UTC")
}

fn temporal_now_instant(
    host: &mut dyn BuiltinHost,
    _this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let ns = (now_ms() as i128) * 1_000_000;
    make_instant(host, ns)
}

fn temporal_now_plain_date_iso(
    host: &mut dyn BuiltinHost,
    _this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let p = decompose_ms(now_ms()).expect("valid now");
    make_plain_date(host, p.year, p.month + 1, p.day)
}

fn temporal_now_plain_datetime_iso(
    host: &mut dyn BuiltinHost,
    _this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let p = decompose_ms(now_ms()).expect("valid now");
    let obj = host.alloc_object(host.intrinsics().object_proto)?;
    let g = host.roots().pin(obj);
    set_data_prop(host, obj, "year", Value::from_i32(p.year), true, true, true)?;
    set_data_prop(
        host,
        obj,
        "month",
        Value::from_i32(i32::from(p.month + 1)),
        true,
        true,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "day",
        Value::from_i32(i32::from(p.day)),
        true,
        true,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "hour",
        Value::from_i32(i32::from(p.hour)),
        true,
        true,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "minute",
        Value::from_i32(i32::from(p.minute)),
        true,
        true,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "second",
        Value::from_i32(i32::from(p.second)),
        true,
        true,
        true,
    )?;
    drop(g);
    Ok(obj)
}

fn make_instant(host: &mut dyn BuiltinHost, ns: i128) -> Result<Value, HostError> {
    let data = TemporalData {
        kind: "Instant",
        epoch_ns: ns,
        year: 0,
        month: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        millisecond: 0,
        tz: "UTC".to_string(),
    };
    let obj = host.alloc_builtin(Box::new(data), host.intrinsics().object_proto)?;
    let g = host.roots().pin(obj);
    set_data_prop(
        host,
        obj,
        "epochMilliseconds",
        Value::from_f64((ns / 1_000_000) as f64),
        false,
        true,
        true,
    )?;
    set_fn(host, obj, "toString", 0, temporal_to_string)?;
    drop(g);
    Ok(obj)
}

fn make_plain_date(
    host: &mut dyn BuiltinHost,
    year: i32,
    month: u8,
    day: u8,
) -> Result<Value, HostError> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return Err(HostError::RangeError(
            "Invalid Temporal.PlainDate".to_string(),
        ));
    }
    let data = TemporalData {
        kind: "PlainDate",
        epoch_ns: 0,
        year,
        month,
        day,
        hour: 0,
        minute: 0,
        second: 0,
        millisecond: 0,
        tz: String::new(),
    };
    let obj = host.alloc_builtin(Box::new(data), host.intrinsics().object_proto)?;
    let g = host.roots().pin(obj);
    set_data_prop(host, obj, "year", Value::from_i32(year), false, true, true)?;
    set_data_prop(
        host,
        obj,
        "month",
        Value::from_i32(i32::from(month)),
        false,
        true,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "day",
        Value::from_i32(i32::from(day)),
        false,
        true,
        true,
    )?;
    set_fn(host, obj, "toString", 0, temporal_to_string)?;
    drop(g);
    Ok(obj)
}

fn temporal_plain_date_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let y = to_integer_or_infinity(host, args.first().copied().unwrap_or(Value::UNDEFINED))? as i32;
    let m = to_integer_or_infinity(host, args.get(1).copied().unwrap_or(Value::UNDEFINED))? as u8;
    let d = to_integer_or_infinity(host, args.get(2).copied().unwrap_or(Value::UNDEFINED))? as u8;
    make_plain_date(host, y, m, d)
}

fn temporal_plain_date_from(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let s = value_to_utf8(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let parts: Vec<&str> = s.trim().split('-').collect();
    if parts.len() != 3 {
        return Err(HostError::RangeError(
            "Invalid PlainDate string".to_string(),
        ));
    }
    let y: i32 = parts[0]
        .parse()
        .map_err(|_| HostError::RangeError("Invalid year".to_string()))?;
    let m: u8 = parts[1]
        .parse()
        .map_err(|_| HostError::RangeError("Invalid month".to_string()))?;
    let d: u8 = parts[2]
        .parse()
        .map_err(|_| HostError::RangeError("Invalid day".to_string()))?;
    make_plain_date(host, y, m, d)
}

fn temporal_instant_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let ns =
        to_integer_or_infinity(host, args.first().copied().unwrap_or(Value::UNDEFINED))? as i128;
    make_instant(host, ns)
}

fn temporal_instant_from(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let s = value_to_utf8(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let ms = parse_iso_date(&s);
    if ms.is_nan() {
        return Err(HostError::RangeError("Invalid Instant string".to_string()));
    }
    make_instant(host, (ms as i128) * 1_000_000)
}

fn temporal_to_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let id = this
        .as_cell()
        .ok_or_else(|| HostError::TypeError("Expected Temporal object".to_string()))?;
    let text = {
        let cell = host
            .heap()
            .get(id)
            .ok_or_else(|| HostError::TypeError("Expected Temporal object".to_string()))?;
        let HeapCell::Builtin(b) = cell.data() else {
            return Err(HostError::TypeError("Expected Temporal object".to_string()));
        };
        let t = b
            .as_any()
            .downcast_ref::<TemporalData>()
            .ok_or_else(|| HostError::TypeError("Expected Temporal object".to_string()))?;
        match t.kind {
            "PlainDate" => format!("{:04}-{:02}-{:02}", t.year, t.month, t.day),
            "Instant" => {
                let ms = (t.epoch_ns / 1_000_000) as f64;
                if let Some(p) = decompose_ms(ms) {
                    format!(
                        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
                        p.year,
                        p.month + 1,
                        p.day,
                        p.hour,
                        p.minute,
                        p.second
                    )
                } else {
                    "Invalid Instant".to_string()
                }
            }
            _ => String::new(),
        }
    };
    host.intern_utf8(&text)
}
