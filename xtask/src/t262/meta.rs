//! Parser do subconjunto de YAML usado no frontmatter dos testes do test262.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Negative {
    pub phase: String,
    pub ty: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    pub includes: Vec<String>,
    pub flags: Vec<String>,
    pub features: Vec<String>,
    pub negative: Option<Negative>,
}

impl Metadata {
    pub fn has_flag(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }

    pub fn has_feature(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Includes,
    Flags,
    Features,
    Negative,
    Other,
}

pub fn parse_metadata(source: &str) -> Metadata {
    let mut meta = Metadata::default();
    let Some(start) = source.find("/*---") else {
        return meta;
    };
    let rest = &source[start + 5..];
    let Some(end) = rest.find("---*/") else {
        return meta;
    };
    let block = &rest[..end];
    let mut field = Field::Other;

    for raw_line in block.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indented = line.starts_with(' ') || line.starts_with('\t');
        if indented {
            match field {
                Field::Includes | Field::Flags | Field::Features => {
                    if let Some(item) = trimmed.strip_prefix("- ") {
                        let item = unquote(item.trim());
                        if !item.is_empty() {
                            list_mut(&mut meta, field).push(item);
                        }
                    }
                }
                Field::Negative => {
                    if let Some(negative) = meta.negative.as_mut() {
                        if let Some((key, value)) = trimmed.split_once(':') {
                            let value = unquote(value.trim());
                            match key.trim() {
                                "phase" => negative.phase = value,
                                "type" => negative.ty = value,
                                _ => {}
                            }
                        }
                    }
                }
                Field::Other => {}
            }
            continue;
        }

        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "includes" => {
                field = Field::Includes;
                if !value.is_empty() {
                    meta.includes.extend(parse_flow_list(value));
                }
            }
            "flags" => {
                field = Field::Flags;
                if !value.is_empty() {
                    meta.flags.extend(parse_flow_list(value));
                }
            }
            "features" => {
                field = Field::Features;
                if !value.is_empty() {
                    meta.features.extend(parse_flow_list(value));
                }
            }
            "negative" => {
                field = Field::Negative;
                let mut negative = Negative::default();
                if value.starts_with('{') && value.ends_with('}') {
                    for pair in value[1..value.len() - 1].split(',') {
                        if let Some((k, v)) = pair.split_once(':') {
                            let v = unquote(v.trim());
                            match k.trim() {
                                "phase" => negative.phase = v,
                                "type" => negative.ty = v,
                                _ => {}
                            }
                        }
                    }
                }
                meta.negative = Some(negative);
            }
            _ => {
                field = Field::Other;
            }
        }
    }
    meta
}

fn list_mut(meta: &mut Metadata, field: Field) -> &mut Vec<String> {
    match field {
        Field::Includes => &mut meta.includes,
        Field::Flags => &mut meta.flags,
        Field::Features => &mut meta.features,
        _ => unreachable!(),
    }
}

fn parse_flow_list(value: &str) -> Vec<String> {
    let value = value.trim();
    let inner = value
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .unwrap_or(value);
    inner
        .split(',')
        .map(|item| unquote(item.trim()))
        .filter(|item| !item.is_empty())
        .collect()
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        value[1..value.len() - 1].to_string()
    } else {
        value.to_string()
    }
}
