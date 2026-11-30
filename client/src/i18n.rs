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
    ToolTemplate,
    MapCharacter,
    MapRemoveDrawing,
    MapRemoveDrawingHint,
    MapNoCharacter,
    CombatTitle,
    CombatRound,
    CombatStart,
    CombatEnd,
    CombatEndSure,
    CombatNext,
    CombatPrev,
    CombatAddSelected,
    CombatAddAll,
    CombatAddAllHint,
    CombatRollGm,
    CombatRollGmHint,
    CombatRoll,
    CombatRollHint,
    CombatHide,
    CombatShow,
    CombatRemove,
    CombatHidden,
    CombatUnknown,
    CombatEmpty,
    CombatYourTurn,
    CombatEndTurn,
    DrawFreehand,
    DrawRect,
    DrawCircle,
    DrawText,
    DrawErase,
    DrawTextHint,
    TemplateCone,
    TemplateSphere,
    TemplateLine,
    TemplateCube,
    MapFeet,
    RulerHint,
    PingHint,
    PingHintGm,
    FogOn,
    FogReveal,
    FogHide,
    FogRevealAll,
    FogHideAll,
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
    CampaignsJoin,
    JoinTitle,
    JoinInvite,
    JoinName,
    JoinSubmit,
    JoinBadInvite,
    JoinBadName,
    JoinUnreachable,
    JoinCertificate,
    JoinNoGame,
    JoinRemoved,
    JoinOther,
    HostOpen,
    HostOpening,
    HostOpened,
    HostElsewhere,
    HostAddress,
    HostHint,
    HostCopy,
    HostEnd,
    HostNoLan,
    HostFailed,
    Players,
    ChatInputHint,
    LiveConnecting,
    LiveReconnecting,
    LiveGameOver,
    LiveSignedOut,
    PlayLeave,
    PlayCharacters,
    PlayNoSheet,
    PlayNoCharacters,
    PlayOtherSystem,
    PlayActing,
    PlayRulesOffline,
    PlayActionFailed,
    PlayNoAnswer,
    PlayNoSystem,
    TableOwner,
    TableOwnerNone,
    MapNoScenes,
    MapNotShown,
    MapNeedsGame,
    NewCampaignSystemHint,
    MapScenes,
    MapActive,
    MapSceneName,
    MapThisScene,
    MapCell,
    MapGrid,
    MapPlayersSee,
    MapShow,
    MapUploading,
    MapDropBackground,
    MapToken,
    MapSize,
    MapHidden,
    MapLocked,
    MapDropToken,
    MapUploadFailed,
    TablePlaceToken,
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
        Key::ToolTemplate => ("Шаблон", "Template"),
        Key::MapRemoveDrawing => ("Удалить", "Remove"),
        Key::MapRemoveDrawingHint => (
            "Убрать рисунок с карты; клавиша Delete — то же",
            "Remove the drawing from the map; the Delete key does the same",
        ),
        Key::MapCharacter => ("Персонаж", "Character"),
        Key::MapNoCharacter => ("Нет", "None"),
        Key::CombatTitle => ("Инициатива", "Initiative"),
        Key::CombatRound => ("Раунд", "Round"),
        Key::CombatStart => ("Начать бой", "Start a fight"),
        Key::CombatEnd => ("Закончить бой", "End the fight"),
        Key::CombatEndSure => ("Точно закончить бой?", "End the fight for sure?"),
        Key::CombatNext => ("Дальше", "Next"),
        Key::CombatPrev => ("Назад", "Back"),
        Key::CombatAddSelected => ("Добавить выбранную", "Add selected"),
        Key::CombatAddAll => ("Добавить все", "Add all"),
        Key::CombatAddAllHint => (
            "Все фишки слоя фишек, которых ещё нет в бою",
            "Every token of the tokens layer not in the fight yet",
        ),
        Key::CombatRollGm => ("Бросить за мастера", "Roll for the GM"),
        Key::CombatRollGmHint => (
            "Инициатива фишкам без владельца, у которых её ещё нет",
            "Initiative for tokens without an owner that have none yet",
        ),
        Key::CombatRoll => ("Бросить", "Roll"),
        Key::CombatRollHint => (
            "Бросок инициативы по правилам системы; без своего броска у системы — 1d20",
            "An initiative roll by the system's rules; 1d20 if the system has none of its own",
        ),
        Key::CombatHide => ("Скрыть", "Hide"),
        Key::CombatShow => ("Показать", "Show"),
        Key::CombatRemove => ("Убрать", "Remove"),
        Key::CombatHidden => ("скрыт", "hidden"),
        Key::CombatUnknown => ("Неизвестный", "Unknown"),
        Key::CombatEmpty => (
            "Выберите фишку на карте и добавьте её в бой",
            "Select a token on the map and add it to the fight",
        ),
        Key::CombatYourTurn => ("Ваш ход", "Your turn"),
        Key::CombatEndTurn => ("Закончить ход", "End turn"),
        Key::DrawFreehand => ("Кисть", "Brush"),
        Key::DrawRect => ("Прямоугольник", "Rectangle"),
        Key::DrawCircle => ("Круг", "Circle"),
        Key::DrawText => ("Текст", "Text"),
        Key::DrawErase => ("Ластик", "Eraser"),
        Key::DrawTextHint => ("Текст и Enter", "Text, then Enter"),
        Key::TemplateCone => ("Конус", "Cone"),
        Key::TemplateSphere => ("Сфера", "Sphere"),
        Key::TemplateLine => ("Линия", "Line"),
        Key::TemplateCube => ("Куб", "Cube"),
        Key::MapFeet => ("фт", "ft"),
        Key::RulerHint => (
            "Тяните от клетки к клетке — расстояние видят все",
            "Drag from cell to cell — everyone sees the distance",
        ),
        Key::PingHint => (
            "Щёлкните по карте, чтобы показать место всем",
            "Click the map to point it out to everyone",
        ),
        Key::PingHintGm => (
            "Щёлкните по карте; с Shift — перевести туда камеры игроков",
            "Click the map; with Shift, move the players' cameras there",
        ),
        Key::FogOn => ("Включён", "On"),
        Key::FogReveal => ("Открыть", "Reveal"),
        Key::FogHide => ("Скрыть", "Hide"),
        Key::FogRevealAll => ("Открыть всё", "Reveal all"),
        Key::FogHideAll => ("Скрыть всё", "Hide all"),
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
        Key::CampaignsJoin => ("ВОЙТИ В ИГРУ", "JOIN A GAME"),
        Key::JoinTitle => ("Войти в игру", "Join a game"),
        Key::JoinInvite => ("Приглашение от мастера", "Invite from the GM"),
        Key::JoinName => ("Ваше имя в игре", "Your name in the game"),
        Key::JoinSubmit => ("Войти", "Join"),
        Key::JoinBadInvite => (
            "Это не приглашение. Скопируйте его у мастера целиком.",
            "This is not an invite. Copy the whole invite from the GM.",
        ),
        Key::JoinBadName => (
            "Имя — от 1 до 64 символов",
            "The name must be 1 to 64 characters",
        ),
        Key::JoinUnreachable => (
            "Компьютер мастера не отвечает. Проверьте, что VPN подключён и игра открыта.",
            "The GM's computer does not answer. Check that the VPN is on and the game is open.",
        ),
        Key::JoinCertificate => (
            "Сервер не совпадает с приглашением. Попросите у мастера свежее.",
            "The server does not match the invite. Ask the GM for a fresh one.",
        ),
        Key::JoinNoGame => (
            "Игра по этому приглашению уже завершена",
            "The game of this invite has ended",
        ),
        Key::JoinRemoved => (
            "Мастер закрыл вам доступ к кампании",
            "The GM removed you from the campaign",
        ),
        Key::JoinOther => ("Не удалось войти:", "Could not join:"),
        Key::HostOpen => ("Открыть для игроков", "Open to players"),
        Key::HostOpening => ("Открываем…", "Opening…"),
        Key::HostOpened => ("Игра открыта", "Game is open"),
        Key::HostElsewhere => (
            "Сейчас открыта другая кампания",
            "Another campaign is open now",
        ),
        Key::HostAddress => ("Адрес", "Address"),
        Key::HostHint => (
            "Через VPN выберите его адрес: Radmin — 26.…, Tailscale — 100.…. Брандмауэр Windows — разрешить.",
            "Over a VPN, pick its address: Radmin 26.…, Tailscale 100.…. Windows firewall: allow.",
        ),
        Key::HostCopy => ("Скопировать приглашение", "Copy invite"),
        Key::HostEnd => ("Завершить игру", "End game"),
        Key::HostNoLan => (
            "У компьютера нет сетевого адреса. Подключите сеть или VPN.",
            "This computer has no network address. Connect a network or VPN.",
        ),
        Key::HostFailed => ("Не удалось открыть игру", "Could not open the game"),
        Key::Players => ("Игроки", "Players"),
        Key::ChatInputHint => (
            "Сообщение или /r 1d20+3 — Enter",
            "Message or /r 1d20+3, then Enter",
        ),
        Key::LiveConnecting => ("Подключаемся…", "Connecting…"),
        Key::LiveReconnecting => (
            "Связь потеряна, переподключаемся…",
            "Connection lost, reconnecting…",
        ),
        Key::LiveGameOver => ("Мастер завершил игру", "The GM ended the game"),
        Key::LiveSignedOut => (
            "Вход больше не действует. Войдите по приглашению снова.",
            "The sign-in is no longer valid. Join with the invite again.",
        ),
        Key::PlayLeave => ("Выйти из игры", "Leave game"),
        Key::PlayCharacters => ("Мои персонажи", "My characters"),
        Key::PlayNoSheet => (
            "Мастер ещё не подключил систему правил. Лист появится, когда он откроет кампанию у себя.",
            "The GM has not brought the game system up yet. The sheet shows up once they open the campaign.",
        ),
        Key::PlayNoCharacters => (
            "Создайте персонажа: введите имя и нажмите «Создать».",
            "Make a character: type a name and press Create.",
        ),
        Key::PlayOtherSystem => (
            "Этот персонаж из другой системы правил.",
            "This character is from another game system.",
        ),
        Key::PlayActing => (
            "Мастер выполняет действие…",
            "The GM is running the action…",
        ),
        Key::PlayRulesOffline => (
            "Мастер сейчас не в сети: действия с листа недоступны.",
            "The GM is offline: sheet actions are not available.",
        ),
        Key::PlayActionFailed => ("Действие не выполнено:", "The action did not run:"),
        Key::PlayNoAnswer => (
            "Мастер не ответил на действие. Проверьте, что игра у него открыта.",
            "The GM did not answer the action. Check that their game is open.",
        ),
        Key::PlayNoSystem => (
            "у мастера нет системы правил этого персонажа.",
            "the GM does not have this character's game system.",
        ),
        Key::TableOwner => ("Игрок", "Player"),
        Key::TableOwnerNone => ("мастер", "GM"),
        Key::MapNoScenes => (
            "Создайте сцену в панели «Сцены»",
            "Create a scene in the Scenes panel",
        ),
        Key::MapNotShown => (
            "Мастер ещё не показал карту",
            "The GM has not shown a map yet",
        ),
        Key::MapNeedsGame => (
            "Стол готовится… Если идёт игра другой кампании, завершите её",
            "The table is getting ready… If another campaign's game is on, end it",
        ),
        Key::NewCampaignSystemHint => (
            "Игровая система кампании: по ней листы персонажей и броски",
            "The campaign's game system: sheets and rolls follow it",
        ),
        Key::MapScenes => ("Сцены", "Scenes"),
        Key::MapActive => ("Эту сцену видят игроки", "Players see this scene"),
        Key::MapSceneName => ("Название сцены", "Scene name"),
        Key::MapThisScene => ("Сцена", "Scene"),
        Key::MapCell => ("Клетка", "Cell"),
        Key::MapGrid => ("Сетка", "Grid"),
        Key::MapPlayersSee => ("Игроки видят эту сцену", "Players see this scene"),
        Key::MapShow => ("Показать игрокам", "Show to players"),
        Key::MapUploading => ("Загружаю картинку…", "Uploading the picture…"),
        Key::MapDropBackground => (
            "Перетащите картинку в окно, чтобы сделать её фоном сцены. Если выбрана фишка, картинка станет её изображением.",
            "Drop a picture onto the window to make it the scene background. With a token selected, it becomes the token's picture.",
        ),
        Key::MapToken => ("Фишка", "Token"),
        Key::MapSize => ("Размер", "Size"),
        Key::MapHidden => ("Скрыта от игроков", "Hidden from players"),
        Key::MapLocked => ("Игроки не двигают", "Players cannot move it"),
        Key::MapDropToken => (
            "Перетащите картинку в окно — она станет изображением фишки.",
            "Drop a picture onto the window to make it the token's picture.",
        ),
        Key::MapUploadFailed => ("Картинка не загрузилась:", "The picture did not upload:"),
        Key::TablePlaceToken => ("На карту", "To the map"),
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
