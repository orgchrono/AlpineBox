use std::collections::BTreeMap;
use std::env;
use std::sync::atomic::{AtomicU8, Ordering};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub enum Locale {
    EnUs,
    PtBr,
    EsEs,
}

impl Locale {
    pub const ALL: [Locale; 3] = [Locale::EnUs, Locale::PtBr, Locale::EsEs];

    pub fn tag(self) -> &'static str {
        match self {
            Locale::EnUs => "en-US",
            Locale::PtBr => "pt-BR",
            Locale::EsEs => "es-ES",
        }
    }

    pub fn kodi_code(self) -> &'static str {
        match self {
            Locale::EnUs => "en_gb",
            Locale::PtBr => "pt_br",
            Locale::EsEs => "es_es",
        }
    }

    pub fn from_tag(raw: &str) -> Option<Locale> {
        let normalized = raw
            .trim()
            .split('.')
            .next()
            .unwrap_or("")
            .replace('_', "-")
            .to_ascii_lowercase();
        if normalized.is_empty() {
            return None;
        }
        if normalized == "pt" || normalized.starts_with("pt-") {
            Some(Locale::PtBr)
        } else if normalized == "es" || normalized.starts_with("es-") {
            Some(Locale::EsEs)
        } else if normalized == "en" || normalized.starts_with("en-") || normalized == "c" || normalized == "posix" {
            Some(Locale::EnUs)
        } else {
            None
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            Locale::EnUs => 0,
            Locale::PtBr => 1,
            Locale::EsEs => 2,
        }
    }

    fn from_u8(val: u8) -> Self {
        match val {
            1 => Locale::PtBr,
            2 => Locale::EsEs,
            _ => Locale::EnUs,
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/generated.rs"));

static ACTIVE_LOCALE: AtomicU8 = AtomicU8::new(0);

pub fn set_locale(locale: Locale) {
    ACTIVE_LOCALE.store(locale.as_u8(), Ordering::Relaxed);
}

pub fn current_locale() -> Locale {
    Locale::from_u8(ACTIVE_LOCALE.load(Ordering::Relaxed))
}

pub fn detect_locale(
    cli_lang: Option<&str>,
    config_locale: Option<&str>,
    default_lang: &str,
) -> Locale {
    if let Some(raw) = cli_lang
        && let Some(loc) = Locale::from_tag(raw)
    {
        return loc;
    }
    if let Ok(raw) = env::var("LINUXBOX_LANG")
        && let Some(loc) = Locale::from_tag(&raw)
    {
        return loc;
    }
    if let Some(raw) = config_locale
        && let Some(loc) = Locale::from_tag(raw)
    {
        return loc;
    }
    for env_key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(raw) = env::var(env_key)
            && let Some(loc) = Locale::from_tag(&raw)
        {
            return loc;
        }
    }
    Locale::from_tag(default_lang).unwrap_or(Locale::EnUs)
}

pub fn t(key: MsgKey) -> &'static str {
    translate(current_locale(), key)
}

pub fn t_locale(locale: Locale, key: MsgKey) -> &'static str {
    translate(locale, key)
}

pub fn tf(key: MsgKey, args: &[(&str, &str)]) -> String {
    tf_locale(current_locale(), key, args)
}

pub fn tf_locale(locale: Locale, key: MsgKey, args: &[(&str, &str)]) -> String {
    format_template(translate(locale, key), args)
}

fn format_template(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after_brace = &rest[start + 1..];
        if let Some(end) = after_brace.find('}') {
            let name = &after_brace[..end];
            if let Some((_, val)) = args.iter().find(|(k, _)| *k == name) {
                out.push_str(val);
            } else {
                out.push('{');
                out.push_str(name);
                out.push('}');
            }
            rest = &after_brace[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct I18nLocaleMeta {
    pub tag: String,
    pub kodi_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct I18nCatalogSchema {
    pub schema_version: u32,
    pub default_locale: String,
    pub supported_locales: Vec<I18nLocaleMeta>,
    pub messages: BTreeMap<String, BTreeMap<String, BTreeMap<String, String>>>,
    pub kodi_po: BTreeMap<String, BTreeMap<String, String>>,
}

pub fn build_i18n_catalog(default_locale: &str) -> I18nCatalogSchema {
    let supported_locales = Locale::ALL
        .iter()
        .map(|loc| I18nLocaleMeta {
            tag: loc.tag().to_string(),
            kodi_code: loc.kodi_code().to_string(),
        })
        .collect();

    let mut messages: BTreeMap<String, BTreeMap<String, BTreeMap<String, String>>> = BTreeMap::new();
    let mut kodi_po: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();

    for &loc in &Locale::ALL {
        let mut loc_sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for &key in ALL_KEYS {
            let (section, name) = msg_section_key(key);
            loc_sections
                .entry(section.to_string())
                .or_default()
                .insert(name.to_string(), translate(loc, key).to_string());
        }
        messages.insert(loc.tag().to_string(), loc_sections);

        let mut po_map = BTreeMap::new();
        for &(id, key) in ALL_KODI_ENTRIES {
            po_map.insert(id.to_string(), translate(loc, key).to_string());
        }
        kodi_po.insert(loc.kodi_code().to_string(), po_map);
    }

    I18nCatalogSchema {
        schema_version: 1,
        default_locale: default_locale.to_string(),
        supported_locales,
        messages,
        kodi_po,
    }
}

pub fn export_i18n_json(default_locale: &str) -> Result<String, serde_json::Error> {
    let catalog = build_i18n_catalog(default_locale);
    Ok(serde_json::to_string_pretty(&catalog)? + "\n")
}

fn po_escape(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

pub fn export_kodi_po(locale: Locale) -> String {
    let mut out = String::new();
    out.push_str("# LinuxBox Kodi Skin strings (generated from SSOT i18n)\n");
    out.push_str("msgid \"\"\n");
    out.push_str("msgstr \"\"\n");
    out.push_str("\"Project-Id-Version: skin.linuxbox\\n\"\n");
    out.push_str("\"MIME-Version: 1.0\\n\"\n");
    out.push_str("\"Content-Type: text/plain; charset=UTF-8\\n\"\n");
    out.push_str("\"Content-Transfer-Encoding: 8bit\\n\"\n");
    out.push_str(&format!("\"Language: {}\\n\"\n\n", locale.kodi_code()));

    for &(id, key) in ALL_KODI_ENTRIES {
        let en = translate(Locale::EnUs, key);
        let tr = translate(locale, key);
        let msgstr = if locale == Locale::EnUs || tr == en {
            ""
        } else {
            tr
        };
        out.push_str(&format!("msgctxt \"#{id}\"\n"));
        out.push_str(&format!("msgid \"{}\"\n", po_escape(en)));
        out.push_str(&format!("msgstr \"{}\"\n\n", po_escape(msgstr)));
    }
    out
}
