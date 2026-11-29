# Документация

| Раздел | Что внутри |
|--------|------------|
| [vision.md](vision.md) | Зачем проект, для кого, ключевые сценарии, что мы **не** делаем |
| [glossary.md](glossary.md) | Единый словарь терминов RU↔EN |
| [roadmap.md](roadmap.md) | Вехи и их состав |

## Архитектура
- [overview.md](architecture/overview.md): компоненты, стек, структура кода, жизненный цикл приложения
- [networking.md](architecture/networking.md): порты, проброс, туннель, STUN/TURN
- [data-model.md](architecture/data-model.md): сущности и хранение
- [protocol.md](architecture/protocol.md): WebSocket-протокол клиент↔сервер
- [security.md](architecture/security.md): аккаунты, вход, роли, видимость данных
- [workspace.md](architecture/workspace.md): рабочая область клиента — панели, тайлинг, выносные окна

## Дизайн
- [visual-language.md](design/visual-language.md): визуальный язык клиента — палитра, шрифты, раскладка, принципы (правила процесса — [skills/frontend.md](../skills/frontend.md))
- [table-screen.md](design/table-screen.md): экран стола
- [wiki-screen.md](design/wiki-screen.md): вики и рабочая область

## Системы
- [authoring.md](systems/authoring.md): как написать игровую систему (пакет, Luau, тесты, MCP для ИИ-агентов)
- [vtt.md](systems/vtt.md): виртуальный стол
- [character-sheet.md](systems/character-sheet.md): лист персонажа (черновик до ADR-0016; формат пакета теперь — в authoring.md)
- [gm-wiki.md](systems/gm-wiki.md): вики мастера
- [mcp-server.md](systems/mcp-server.md): MCP-инструменты для ведения игры (черновик; авторство систем уже есть в `ttrpg-core.exe mcp`)
- [content-library.md](systems/content-library.md): общая библиотека контента на GitHub (черновик)

## Решения (ADR)
- [0000-template.md](adr/0000-template.md): шаблон
- [0001](adr/0001-go-server-ts-client.md): Go-сервер + TypeScript-клиент в одном бинарнике
- [0002](adr/0002-embedded-sfu-pion.md): встроенный SFU на pion
- [0003](adr/0003-sqlite-pure-go.md): SQLite без CGO
- [0004](adr/0004-dnd-5e-srd-5-2.md): D&D 5e 2024 / SRD 5.2
- [0005](adr/0005-connectivity-ports-and-tunnel.md): подключение через проброс портов и туннель
- [0006](adr/0006-wiki-gm-only-no-crdt.md): вики только для мастера, без CRDT
- [0007](adr/0007-license-agpl-3.md): лицензия AGPL-3.0
- [0008](adr/0008-accounts-and-game-sessions.md): локальные аккаунты и игровые сессии вместо инвайтов
- [0009](adr/0009-rules-engine-content-as-data.md): правила 5e как данные и поэтапный движок правил
- [0010](adr/0010-local-mcp-server.md): MCP-сервер для ИИ-ассистента мастера
- [0011](adr/0011-community-content-library-github.md): общая библиотека контента на GitHub
- [0012](adr/0012-pixijs-scene-canvas.md): холст сцены на PixiJS
- [0013](adr/0013-playwright-e2e.md): Playwright для e2e-тестов
- [0014](adr/0014-workspace-dockview.md): рабочая область на dockview
- [0015](adr/0015-lan-https-self-signed.md): HTTPS в локальной сети на самоподписанном сертификате
- [0016](adr/0016-ttrpg-core-pivot.md): TTRPG CORE — переносной клиент на Rust, Go-сервер внутри, системы на Luau

## Процесс
- [conventions.md](process/conventions.md): соглашения по коду, коммитам, i18n
- Остальное — в [CLAUDE.md](../CLAUDE.md)

## Статусы документов

В начале каждого документа в `systems/` и `architecture/` стоит строка статуса:
- `draft`: черновик, возможны большие изменения, код по нему писать только после уточнения;
- `review`: ждёт подтверждения пользователя;
- `stable`: утверждено, код должен соответствовать документу.
