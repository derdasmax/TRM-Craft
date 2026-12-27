//! Eigenschaften der Server-Software, gleiche Werte wie `LOADER_INFO` der Electron-Version.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoaderInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub bedrock: bool,
    pub proxy: bool,
    /// Kann mit Geyser und Floodgate für Bedrock-Spieler geöffnet werden.
    pub crossplay: bool,
    /// Ordner für Erweiterungen.
    pub ext_folder: Option<&'static str>,
    pub default_port: u16,
}

const fn server(id: &'static str, label: &'static str, crossplay: bool, ext_folder: Option<&'static str>) -> LoaderInfo {
    LoaderInfo {
        id,
        label,
        bedrock: false,
        proxy: false,
        crossplay,
        ext_folder,
        default_port: 25565,
    }
}
const fn proxy(id: &'static str, label: &'static str) -> LoaderInfo {
    LoaderInfo {
        id,
        label,
        bedrock: false,
        proxy: true,
        crossplay: false,
        ext_folder: Some("plugins"),
        default_port: 25577,
    }
}

pub const ALL: [LoaderInfo; 14] = [
    LoaderInfo {
        id: "bedrock",
        label: "Bedrock",
        bedrock: true,
        proxy: false,
        crossplay: false,
        ext_folder: None,
        default_port: 19132,
    },
    LoaderInfo {
        id: "pocketmine",
        label: "PocketMine",
        bedrock: true,
        proxy: false,
        crossplay: false,
        ext_folder: Some("plugins"),
        default_port: 19132,
    },
    server("paper", "Paper", true, Some("plugins")),
    server("purpur", "Purpur", true, Some("plugins")),
    server("folia", "Folia", true, Some("plugins")),
    server("spigot", "Spigot", true, Some("plugins")),
    server("vanilla", "Vanilla", false, None),
    server("fabric", "Fabric", false, Some("mods")),
    server("quilt", "Quilt", false, Some("mods")),
    server("forge", "Forge", false, Some("mods")),
    server("neoforge", "NeoForge", false, Some("mods")),
    proxy("velocity", "Velocity"),
    proxy("waterfall", "Waterfall"),
    proxy("bungeecord", "BungeeCord"),
];

pub fn get(id: &str) -> Option<&'static LoaderInfo> {
    ALL.iter().find(|l| l.id == id)
}
