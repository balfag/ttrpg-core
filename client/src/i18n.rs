//! Interface strings. Every key is a variant of [`Key`] and [`tr`] matches it
//! exhaustively, so a string cannot be missing in one of the languages.

use serde::{Deserialize, Serialize};

/// Interface language.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Ru,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Ru, Lang::En];

    /// Name of the language in that language.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::Ru => "Русский",
            Lang::En => "English",
        }
    }
}

/// Interface string identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    NavCampaigns,
    NavSystems,
    NavSettings,
    CampaignsEmpty,
    CampaignsNew,
    SystemsEmpty,
    SettingsLanguage,
    SettingsDataFolder,
    GameBack,
    ToolSelect,
    ToolRuler,
    ToolPing,
    ToolDraw,
    ToolFog,
}

/// Translated string for `key`.
pub fn tr(lang: Lang, key: Key) -> &'static str {
    let (ru, en) = match key {
        Key::NavCampaigns => ("Кампании", "Campaigns"),
        Key::NavSystems => ("Системы", "Systems"),
        Key::NavSettings => ("Настройки", "Settings"),
        Key::CampaignsEmpty => ("Кампаний пока нет", "No campaigns yet"),
        Key::CampaignsNew => ("НОВАЯ", "NEW"),
        Key::SystemsEmpty => ("Игровых систем пока нет", "No game systems yet"),
        Key::SettingsLanguage => ("Язык интерфейса", "Interface language"),
        Key::SettingsDataFolder => ("Папка данных", "Data folder"),
        Key::GameBack => ("Кампании", "Campaigns"),
        Key::ToolSelect => ("Выбор", "Select"),
        Key::ToolRuler => ("Линейка", "Ruler"),
        Key::ToolPing => ("Пинг", "Ping"),
        Key::ToolDraw => ("Рисунок", "Draw"),
        Key::ToolFog => ("Туман", "Fog"),
    };
    match lang {
        Lang::Ru => ru,
        Lang::En => en,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_round_trips_through_json() {
        for lang in Lang::ALL {
            let json = serde_json::to_string(&lang).unwrap();
            assert_eq!(serde_json::from_str::<Lang>(&json).unwrap(), lang);
        }
        assert_eq!(serde_json::to_string(&Lang::Ru).unwrap(), "\"ru\"");
    }

    #[test]
    fn languages_differ() {
        assert_ne!(
            tr(Lang::Ru, Key::NavCampaigns),
            tr(Lang::En, Key::NavCampaigns)
        );
    }
}
