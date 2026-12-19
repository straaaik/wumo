# M1.2 и M1.3 · Фокус, передача STL и миниатюры

13 декабря 2026 года · Windows 11 x64 · Rust 1.100.1 MSVC. Все проверки используют синтетические данные. Редактор сохраняет [утверждённую компоновку](../decisions/0003-widget-navigation.md). Технические окна и COM-клиент запускаются отдельно. Системные клавиши, трей, регистрация обработчика и рабочая история исключены из сценария.

Продолжение от 14 декабря — [панель у края, тайм-аут дерева, ограничение памяти и задержка IStream](M1-edge.md). Результаты ниже относятся к прогонам 13 декабря.

## Пассивный просмотр

[Тестовый источник](../crates/wumo-win/examples/focus_source.rs) создаёт обычное окно Windows с полем ввода. Сначала он ненадолго снимает фокус со своего поля и возвращает его. Эта контрольная потеря обнаружена. После обнуления счётчиков источник по очереди запускает обе пробы. Перед показом они получают [одинаковый кадр STL](../probes/passive.rs) из отдельного процесса. Измерений времени старта нет.

| [Прогон focus07](../artifacts/m1/focus07/trace.log) | Показы | Проверки состояния | Из них при видимом окне поверх остальных | Потеря фокуса / деактивация |
|---|---:|---:|---:|---:|
| [Slint](../probes/slint/examples/passive_slint.rs) · Release | 3 из 3 | 379 | 312 | 0 / 0 |
| [GPUI](../probes/gpui/examples/passive_gpui.rs) · Dev | 3 из 3 | 424 | 328 | 0 / 0 |

Источник сверяет передний план, активное окно и фокус поля через [GetGUIThreadInfo](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getguithreadinfo) и GetForegroundWindow. Дополнительно он учитывает WM_ACTIVATE и [EN_KILLFOCUS](https://learn.microsoft.com/en-us/windows/win32/controls/en-killfocus). Состояние совпало перед запуском каждого процесса, во всех наблюдениях и после выхода. Для подтверждения показа нужны совпадение PID и заголовка, видимое окно положительного размера поверх остальных, минимум три наблюдения на интервале от 300 мс и отметка отрисовки. [Итог](../artifacts/m1/focus07/check.log) · [SHA-256 программ](../artifacts/m1/focus07/binaries.log) · [Сборка](../artifacts/m1/stream-final-build.log).

Slint задаёт [with_active(false)](https://docs.rs/winit/0.30.13/winit/window/struct.WindowAttributes.html#method.with_active) и проверяет цвет в снимке собственного окна. GPUI использует [WindowOptions](https://docs.rs/gpui/0.3.0/gpui/struct.WindowOptions.html) с `focus: false`, `PopUp` и подтверждает следующий кадр через `on_next_frame`. Хеш FNV-1a исходного RGBA 512 × 512 у всех шести показов равен `e9f42ca3a28ad5f7`. Пиксели окон после композиции между собой не сравнивались. Проверки щелчков по просмотру, удержания клавиши, сворачивания панели к краю, Проводника и смены DPI остаются открытыми.

## Обрыв родителя

[Тест REN-01](../crates/wumo-win/src/child/parent_exit.rs) запускает тестового родителя и настоящий `wumo-render.exe` в [Job Object](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects). Родитель записывает 131 072 из 500 084 байт STL в канал ёмкостью 65 536 байт и ждёт подтверждения. Через [DuplicateHandle](https://learn.microsoft.com/en-us/windows/win32/api/handleapi/nf-handleapi-duplicatehandle) наблюдатель получает дескриптор процесса рендера и копию записывающего конца канала. Задание остаётся у родителя.

После проверки, что рендер ещё жив, родитель завершается с кодом 41 без вызова Drop у Worker. Наблюдатель подтвердил выход рендера в пределах 2 секунд после завершения родителя. Канал записи всё ещё был открыт, что исключает обычное окончание ввода. В отдельной проверке при отказе в назначении Job прочитано 0 байт, в контрольной попытке 1 284. [Лог OPS-01](../artifacts/m1/stream-final-ops.log) содержит 13 обычных тестов и три отдельных запуска после сборки Release.

В [общем коде передачи](../crates/wumo-preview/src/session.rs) длина конечного источника сверяется до выдачи кадра. Заявленные 1 285 байт при 1 284 фактических и 1 284 при 1 289 дали ошибку. Избыток не попал в канал. Следующие 1 284 из 1 284 дали кадр. Подмена версии, номера и статуса ответа проверена отдельно. Повторный [сценарий просмотра](../artifacts/m1/stream02.log) прошёл на бинарном и текстовом STL, кольце с 165 904 гранями, 300 запросах камеры, отмене, ошибках и экспорте.

## Миниатюра из потока

[Отдельный клиент](../probes/com/src/main.rs) внутри одного STA создаёт [локальную фабрику](../probes/com/src/provider.rs) и вызывает [IClassFactory](https://learn.microsoft.com/en-us/windows/win32/api/unknwn/nf-unknwn-iclassfactory-createinstance), [IInitializeWithStream](https://learn.microsoft.com/en-us/windows/win32/api/propsys/nf-propsys-iinitializewithstream-initialize) и [IThumbnailProvider](https://learn.microsoft.com/en-us/windows/win32/api/thumbcache/nf-thumbcache-ithumbnailprovider-getthumbnail). Данные поступают из SHCreateMemStream. Каждый запрос корректного размера после инициализации передаёт поток в одноразовый процесс. Разбор STL и растеризация происходят там. Фабрика возвращает [32-битный DIB](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-createdibsection) с порядком BGRA и строками сверху вниз.

- При запросе 256 получено 256 × 256, при 512 и 1024 получено 512 × 512. В пробе 512 — верхняя граница. Для уменьшения используется ближайший пиксель. Проверены шаг строки, 32 бита, прозрачные и непрозрачные пиксели и порядок строк через GetDIBits. У текущего рендера альфа только 0 или 255.
- Отвергнуты агрегация, неизвестный интерфейс, обращение до инициализации, повторная инициализация, нулевой размер и обрезанный STL из 85 байт. При отказе GetThumbnail выходной HBITMAP пуст, тип альфы неизвестен.
- Последний HBITMAP читается после освобождения поставщика. Счётчики живых поставщиков, блокировок сервера и ошибок удаления GDI-объектов равны нулю. Проверки выполняет клиент при запуске. Модульных тестов у отдельной программы COM нет.
- [PNG из HBITMAP](../artifacts/m1/com02/thumbnail.png) и [PNG из просмотрщика](../artifacts/m1/stream02.png) совпали по SHA-256 `58C803A795166815FC559A797D7023E01D22B53B124F9F720CB3B8B987EC675B`. Проверены [сборка](../artifacts/m1/com02-build.log), [ответы](../artifacts/m1/com02/trace.log), [чтение PNG через System.Drawing](../artifacts/m1/com02/check.log) и [хеши программ](../artifacts/m1/com02/binaries.log).

Проба требует конечного потока с Stat и Seek. Таймер завершает процесс рендера, но зависание самого IStream при синхронном чтении требует отдельного испытания. Пока нет DLL, проверки загрузки и выгрузки в системном процессе, регистрации и запуска в Проводнике. Также открыты тесты завершения дерева с потомками и проверка на Windows 10.

## Повторение

Из `Wumo 2.0/` в PowerShell 7.4+ с локальными зависимостями и данными m0b. Для нового прогона заменить имена каталогов и выходного PNG на свободные. Запуск Test-Passive требует интерактивного рабочего стола. Если тестовый источник не получил передний план в течение 45 секунд, прогон заблокирован до показа проб. Во время показа оставить фокус в тестовом поле.

```powershell
pwsh -NoProfile -File ./qa/Check.ps1
pwsh -NoProfile -File ./qa/Build-Passive.ps1 -Offline -Check
pwsh -NoProfile -File ./qa/Test-Passive.ps1 -Run focus-repeat -Repeat 3
pwsh -NoProfile -File ./qa/Test-Com.ps1 -Run com-repeat -Offline -Check
. './qa/Rust.ps1'
cargo run --locked --release -p wumo-preview --example check -- 'artifacts/rust-qa/m0b/models' 'artifacts/m1/stream-repeat.png'
$hashes = Get-FileHash -LiteralPath 'artifacts/m1/stream-repeat.png','artifacts/m1/com-repeat/thumbnail.png'
if ($hashes[0].Hash -ne $hashes[1].Hash) { throw 'Миниатюры не совпали' }
```

[Редактор и выбор UI](M1.md#кандидаты-ui) · [Предложение по протоколу](../decisions/0002-preview-process.md) · [Прогресс](../PROGRESS.md)
