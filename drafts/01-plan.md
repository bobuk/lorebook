> **Устарело в главном:** модель «файлы — правда» заменена на «SQLite — правда», см. `drafts/02-store.md` (решение 14). Остальное — команды, области, spruce — в силе.

# Papirus · часть 1: план

> Черновик для обсуждения (как `drafts/` в cm). Что решено по умолчанию — уже записано в `docs/memory/` как решения 1–13 и правится через вопросы ниже. Без ответа на вопрос — остаётся рекомендация.

**TL;DR.** `pp` — это `cm memory` без daemon: память проекта живёт в репозитории файлами Markdown с TOML-шапкой, SQLite с FTS5 — только кэш для поиска, который собирается из файлов. Черновик записи = изменение на ветке, публикация = merge в main; историю версий даёт git. Виды записей и области настраиваются в `papirus.toml`, области привязываются к путям кода — так `pp context src/foo.rs` выдаёт агенту нужный кусок спецификации и решения. spruce — по желанию: `pp` видит задачу-ветку, её журнал и промпты, из которых появилось решение.

## Как это устроено в cm (что я прочитал)

- Крейт `cm-memory` (~6 тыс. строк): одно SQLite-хранилище на Проект — `areas`, `records`, `versions`, `links`, FTS5 (`surface` + `stems`), переводы, миграции.
- Виды: decision (журнал, `d-NNNN`), spec (по одной на область), logic, map, lesson (cue/lesson/evidence), board_history (не выгружается). ADR — флаг решения.
- Версии: pending → active → replaced/dropped; у pending есть carrier (Ticket или memory change); Train при landing публикует и выгружает `docs/memory/` байт в байт (`version`, `seq`, `base`, `history/<key>/<version>.md`).
- Связи `replaces` и `why`, без петель; лимиты токенов (~10 000 на spec, ~300 на short).
- Поиск: FTS5 + BM25 + префиксы + snowball-основы обоих языков, запрос переводится на английский моделью.
- Handoff агенту: spec области + 3–5 ближайших решений. Бригадир раз в день «дефрагментирует» память и сверяет её с кодом.
- CLI: `search`, `show`, `history`, `area`, `record` (внутри Run), `add`, `edit`, `import`, `adopt`, `discard`, lessons.

## Главное отличие: файлы — правда, индекс — кэш

В cm источник правды — хранилище daemon, а `docs/memory/` — выгрузка. Отсюда carriers, landing, `adopt`/`discard` «чужих» файлов, проверка базовой версии, папка `history/`. У `pp` нет daemon, поэтому всё переворачивается:

| cm | pp |
|---|---|
| хранилище SQLite — правда | файлы в `docs/memory/` — правда, `index.db` — кэш, удалил — пересобрался |
| pending-версия на Ticket | изменение файла на ветке |
| landing через Train | обычный merge (или `spruce merge`) |
| `version`, `seq`, `base`, `history/` | `git log` файла; версия = хеш содержимого, считается, а не хранится |
| «чужие» и правленые руками файлы | их нет: править руками — нормальный путь, `pp fmt` выравнивает |
| перевод и дефрагментация моделью | в `pp` нет LLM: внешняя команда-хук и промпт-шаблоны для агента |
| board_history | не берём |

## Модель

- **Запись** = один файл. Поля шапки: `key`, `kind`, `area`, `state` (`active` / `replaced` / `draft`), `title`, `short` (необязательно — иначе первый абзац тела), `replaces`, `replaced_by`, `why`, `refs` (пути кода), `author`, `human`, `adr`, `at` (дата), плюс поля вида (у lesson — `cue`).
- **Виды** задаются в `papirus.toml`: папка, шаблон ключа (`d-{number:04}`, `logic-{slug}`, `spec-{area}`), лимиты токенов, обязательные поля. По умолчанию — виды cm (decision, spec, logic, map, lesson); проект добавляет свои: `plan`, `runbook`, `glossary`, `adr`…
- **Области** (`areas/<key>.md`): название, порядок, `parent` (иерархия для больших проектов) и `paths` — glob-ы кода, которые относятся к области.
- **Связи**: `replaces` (новое решение → старое; у старого `pp` ставит `state = "replaced"` и `replaced_by`), `why` (правило → решение), `refs` (запись → код). Петли запрещены.

Пример решения:

````markdown
```toml
key = "d-0004"
kind = "decision"
number = 4
area = "format"
state = "active"
author = "agent"
human = false
adr = false
title = "Record file format"
replaces = []
why = []
at = 2026-12-15
```

One record is one Markdown file with a TOML head in a fenced block. …
````

Читаем и формат cm (`format = 1` его `docs/memory/`): поля `version`, `seq`, `base`, число в `at` принимаются, `history/` пропускается. `pp import --from cm` переносит память cm как есть.

## Конфиг `papirus.toml`

В корне репозитория; `pp` ищет его вверх от текущей папки (как git). Пример — `papirus.toml` этого репозитория. Там же: корень памяти (`root = "docs/memory"`), язык записей и язык человека (для основ слов), кодировка токенизатора, виды, режим spruce, `[[include]]` для памяти соседних репозиториев.

## Индекс и поиск

- SQLite (rusqlite, bundled) + FTS5, BM25, префиксы и snowball-основы языка записей и языка человека (как в cm).
- Лежит в `<git common dir>/papirus/index.db` — общий для всех worktree, не коммитится; вне git — в кэше XDG.
- Обновляется сам перед каждым чтением: сравнение (путь, mtime, размер) → хеш → переиндексация только изменённых файлов. Цель — `pp search` < 50 мс на тысяче записей.
- Перевод запроса — опционально, внешней командой (`[translate] command = "..."`), результат кэшируется в индексе.

## Команды `pp`

Все с `--json`, неинтерактивные, с фиксированными кодами выхода (как у spruce), найденный корень можно задать `-C`.

| Команда | Что делает |
|---|---|
| `pp init [--from-cm PATH]` | `papirus.toml`, папки, блок в `AGENTS.md` |
| `pp search Q [--kind] [--area] [--all]` | поиск; `--all` — и заменённые записи |
| `pp show KEY` | запись целиком, со связями в обе стороны |
| `pp area [KEY]` | список областей или область: spec + её решения |
| `pp context PATH… \| --area A \| --query Q [--budget N]` | блок для агента: spec области + 3–5 ближайших решений, в пределах бюджета токенов |
| `pp add --kind --area --title [--text\|--file] [--replaces] [--why] [--refs]` | новая запись; номер решения — сразу |
| `pp edit KEY [--title] [--short] [--text\|--file]` | правка (или `$EDITOR`, если терминал) |
| `pp history KEY` | версии из `git log`, с spruce — ветки и промпты |
| `pp status` | что изменено в памяти на этой ветке против main |
| `pp lint` | схема шапок, связи, петли, лимиты токенов, двойные номера, `refs` на несуществующий код; для CI |
| `pp fmt [--check]` | приводит файлы к каноническому виду байт в байт |
| `pp stale` | записи, чей код (`refs`, `paths` области) менялся после `at` |
| `pp renumber` | разводит одинаковые номера решений, правит ссылки на них |
| `pp import [--from cm\|adr\|md] PATH` | импорт: память cm, папка ADR (MADR/adr-tools), просто Markdown |
| `pp lesson add --cue --text [--evidence]` | урок |
| `pp agent install <claude\|codex\|…>` | блок в `AGENTS.md`, skill, по желанию хук, который подаёт `pp context` |
| `pp defrag --prompt` | не правит сам: выдаёт задание агенту — что длинно, что дублируется, что противоречит |
| `pp index [--rebuild]` | индекс вручную (обычно не нужно) |

Позже: `pp mcp` — MCP-сервер (stdio) с `search`/`show`/`context`/`add`.

## Агенты

- Агент читает: `pp context <файлы задачи>` перед работой, `pp search` перед тем, как менять поведение.
- Агент пишет: `pp add` / `pp edit` — это обычные изменения файлов на его ветке, их видно в diff и ревью.
- Блок «как пользоваться памятью» — только в `AGENTS.md`; если нет `CLAUDE.md`, `pp` создаёт его одной строкой `@AGENTS.md` (как в cm).
- Короткие записи важнее полных: `pp lint` следит за лимитами, `pp defrag --prompt` — за порядком.

## Большие проекты

- Области с `parent` и `paths`: файл кода → область → её spec и решения. Без этого `pp context` в монорепозитории бесполезен.
- Несколько корней памяти: вложенные `papirus.toml` (подпроекты монорепо) и `[[include]]` соседних репозиториев; `pp search --everywhere`.
- `pp stale` и `pp lint` — дешёвая замена ежедневной сверке Бригадира: что устарело, видно без LLM.
- Документация, не только решения: `plan`, `runbook`, `glossary` — те же файлы, тот же поиск, те же связи.

## spruce (по желанию)

Включается сам, если в репозитории есть `.spruce/` и `pp` собран с feature `spruce` (через `spruce-vcs-core`, без вызова бинаря).

1. **Ветка = задача.** `pp status` знает задачу и сравнивает с `origin/main`.
2. **Описание ветки.** `pp desc` даёт раздел «Memory: d-0014 new, spec-index changed» для `spruce desc --append`; squash-коммит в main несёт его.
3. **Происхождение.** `pp why KEY` → коммит → задача → шаг журнала → промпт, из которого появилось решение (через `Repo::why` на строке шапки).
4. **Поиск по журналу.** `pp search --journal` добавляет промпты и ответы агентов: «почему так» часто есть в разговоре, а не в решении.
5. **Уроки из сессий.** `pp lesson add --from-session S` заполняет evidence ссылкой на сессию.
6. **Номера при параллельных ветках.** Две ветки с новым `d-0014.md` дают add/add-конфликт при `spruce merge`; после `spruce pull` — `pp renumber`.

## Архитектура

```
crates/papirus-core    формат, конфиг, модель, индекс, поиск, lint, context; без stdout и env (как spruce-vcs-core)
crates/papirus-spruce  мост к spruce-vcs-core (feature `spruce`)
crates/papirus         бинарь `pp`: clap, вывод, коды выхода
```

Библиотеки: `rusqlite` (bundled, FTS5), `rusqlite_migration`, `rust-stemmers`, `tiktoken-rs`, `toml_edit` (детерминированная запись шапки), `pulldown-cmark` (первый абзац, ссылки), `globset`, `clap`, `serde`; git — подпроцессом, как в spruce. Тесты — `insta`, `rstest`, `proptest` (запись → чтение → запись байт в байт).

## Этапы

1. **Формат.** Workspace, чтение/запись записей и `papirus.toml`, `pp init/show/area/add/edit/fmt/lint`. Критерий: память самого papirus проходит `pp lint` и `pp fmt --check`.
2. **Поиск.** Индекс, основы, токены; `pp search`, `pp context`. Критерий: на копии `cm/docs/memory` (600+ записей) поиск находит то же, что `cm memory search`.
3. **Git.** `pp history/status/stale/renumber`, импорт из cm и ADR.
4. **Агенты.** `pp agent install`, skill, хук, `pp defrag --prompt`; потом `pp mcp`.
5. **spruce.** Feature `spruce`, `pp why`, `pp desc`, `--journal`, уроки из сессий.

## Как ведём документацию papirus

С этого черновика — в самом papirus: `papirus.toml` + `docs/memory/` (области, spec, решения, план `plans/roadmap.md`). Пока `pp` нет, файлы пишутся руками в его формате; когда появится этап 1, первая проверка — `pp lint` по ним. Обсуждения — в `drafts/` на русском, итог — решения на простом английском (как в cm). Решение, которое меняет другое, ставит тому `state = "replaced"`.

## Вопросы

:::question
Язык записей памяти

- [ ] Простой английский, как в cm; поиск понимает и русский запрос (основы обоих языков), черновики — по-русски
- [ ] По-русски
- [ ] Язык задаёт каждый проект в `papirus.toml`, для papirus — английский

Recommended: Язык задаёт каждый проект в `papirus.toml`, для papirus — английский
:::

:::question
Номера решений при параллельной работе

- [ ] Номер сразу при `pp add` (выше всех в дереве и в main); совпадение ловят `pp lint` и add/add-конфликт, разводит `pp renumber`
- [ ] На ветке ключ `new-<slug>`, номер даёт `pp seal` перед merge (`spruce finish` или CI)
- [ ] Без номеров: короткие id из хеша

Recommended: Номер сразу при `pp add` (выше всех в дереве и в main); совпадение ловят `pp lint` и add/add-конфликт, разводит `pp renumber`
:::

:::question
Отношения с cm

- [ ] `pp` читает память cm и импортирует её; что делать с `cm-memory` — решим, когда papirus-core дозреет
- [ ] Сразу проектировать papirus-core как замену `cm-memory` (cm будет хранить память в файлах через papirus)
- [ ] Независимые проекты, совместимость с cm не нужна

Recommended: `pp` читает память cm и импортирует её; что делать с `cm-memory` — решим, когда papirus-core дозреет
:::

:::question
Как подключать spruce

- [ ] Cargo feature `spruce` через библиотеку `spruce-vcs-core`, по умолчанию включена; работает, только если в репо есть `.spruce/`
- [ ] Вызывать бинарь `spruce --json` подпроцессом, без зависимости при сборке
- [ ] Feature выключена по умолчанию

Recommended: Cargo feature `spruce` через библиотеку `spruce-vcs-core`, по умолчанию включена; работает, только если в репо есть `.spruce/`
:::

:::question
Где хранить индекс

- [ ] `<git common dir>/papirus/index.db` — один на все worktree; вне git — кэш XDG
- [ ] `.papirus/index.db` в корне, в `.gitignore`

Recommended: `<git common dir>/papirus/index.db` — один на все worktree; вне git — кэш XDG
:::
