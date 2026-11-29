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
    CampaignsEmptyHint,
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
    StatusStarting,
    StatusFailed,
    StatusLogHint,
    NewCampaignTitle,
    NewCampaignName,
    NewCampaignHint,
    Cancel,
    Create,
    ErrorCampaignName,
    ErrorNetwork,
    ErrorRejected,
    SystemsAgent,
    SystemsAgentHint,
    SystemsReset,
    SystemsTests,
    SystemsProblems,
    SystemsLog,
    SystemsLogEmpty,
    Copy,
    Copied,
    TableSystem,
    TableSystemNone,
    TableSystemMissing,
    TablePickSystem,
    TableCharacters,
    TableCharacterName,
    TableNoCharacters,
    TableDelete,
    TableDeleteConfirm,
    TableChat,
    TableChatEmpty,
}

/// Translated string for `key`.
pub fn tr(lang: Lang, key: Key) -> &'static str {
    let (ru, en) = match key {
        Key::NavCampaigns => ("Кампании", "Campaigns"),
        Key::NavSystems => ("Системы", "Systems"),
        Key::NavSettings => ("Настройки", "Settings"),
        Key::CampaignsEmpty => ("Кампаний пока нет", "No campaigns yet"),
        Key::CampaignsEmptyHint => (
            "Создайте первую кнопкой «Новая» внизу",
            "Create the first one with the New button below",
        ),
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
        Key::StatusStarting => (
            "Запускаем сервер кампаний…",
            "Starting the campaign server…",
        ),
        Key::StatusFailed => (
            "Не удалось запустить сервер кампаний",
            "The campaign server did not start",
        ),
        Key::StatusLogHint => ("Подробности в журнале", "Details are in the log"),
        Key::NewCampaignTitle => ("Новая кампания", "New campaign"),
        Key::NewCampaignName => ("Название", "Name"),
        Key::NewCampaignHint => (
            "Например, Тени над Вельдом",
            "For example, Shadows over Veld",
        ),
        Key::Cancel => ("Отмена", "Cancel"),
        Key::Create => ("Создать", "Create"),
        Key::ErrorCampaignName => (
            "Название — от 1 до 200 символов",
            "The name must be 1 to 200 characters",
        ),
        Key::ErrorNetwork => (
            "Сервер не ответил. Попробуйте ещё раз",
            "The server did not answer. Try again",
        ),
        Key::ErrorRejected => ("Сервер отклонил запрос", "The server rejected the request"),
        Key::SystemsAgent => ("ИИ-агент", "AI agent"),
        Key::SystemsAgentHint => (
            "Добавьте эту команду как MCP-сервер в Claude Code или другой агент — он сможет писать и проверять системы.",
            "Add this command as an MCP server in Claude Code or another agent so it can write and check systems.",
        ),
        Key::SystemsReset => ("Сбросить лист", "Reset sheet"),
        Key::SystemsTests => ("Тесты", "Tests"),
        Key::SystemsProblems => ("Проблемы в пакете", "Package problems"),
        Key::SystemsLog => ("Журнал", "Log"),
        Key::SystemsLogEmpty => (
            "Нажмите действие на листе — результат появится здесь.",
            "Press an action on the sheet; its result shows up here.",
        ),
        Key::Copy => ("Копировать", "Copy"),
        Key::Copied => ("Скопировано", "Copied"),
        Key::TableSystem => ("Система", "System"),
        Key::TableSystemNone => ("не выбрана", "not chosen"),
        Key::TableSystemMissing => (
            "Нет пакета системы в data/systems:",
            "No system package in data/systems:",
        ),
        Key::TablePickSystem => (
            "Выберите игровую систему кампании — из её пакета строятся листы персонажей.",
            "Choose the campaign's game system: character sheets are built from its package.",
        ),
        Key::TableCharacters => ("Персонажи", "Characters"),
        Key::TableCharacterName => ("Имя нового персонажа", "New character's name"),
        Key::TableNoCharacters => (
            "Персонажей пока нет. Введите имя и нажмите «Создать».",
            "No characters yet. Type a name and press Create.",
        ),
        Key::TableDelete => ("Удалить", "Delete"),
        Key::TableDeleteConfirm => ("Точно удалить?", "Delete for good?"),
        Key::TableChat => ("Чат", "Chat"),
        Key::TableChatEmpty => (
            "Результаты действий с листа появятся здесь.",
            "Results of sheet actions show up here.",
        ),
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
