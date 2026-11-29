use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ProfileSpec {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub packages: PackageList,
    #[serde(default)]
    pub openrc: OpenRcSpec,
    #[serde(default)]
    pub hub_links: Vec<HubLink>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct PackageList {
    #[serde(default)]
    pub alpine_required: Vec<String>,
    #[serde(default)]
    pub alpine_optional: Vec<String>,
    #[serde(default)]
    pub debian_required: Vec<String>,
    #[serde(default)]
    pub debian_optional: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct OpenRcSpec {
    #[serde(default)]
    pub sysinit: Vec<String>,
    #[serde(default)]
    pub boot: Vec<String>,
    #[serde(default)]
    pub default: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct HubLink {
    pub name: String,
    pub port: u16,
    #[serde(default = "default_root_path")]
    pub path: String,
}

fn default_root_path() -> String {
    "/".to_string()
}
