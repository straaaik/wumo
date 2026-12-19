# Wumo 2.0

Прототип Wumo на Rust для Windows 10 и 11 x64. Интерфейс на [Slint](decisions/0006-slint.md) позволяет настроить вид встроенной миниатюры и опробовать панель буфера обмена на примерах. В этой сборке настройки действуют до закрытия окна. Системные обработчики Проводника, глобальные клавиши и захват буфера отключены.

[Текущее состояние](PROGRESS.md) · [Дорожная карта](ROADMAP.md) · [ТЗ](spec.md) · [Приёмка](acceptance.md) · [Решения](decisions/README.md)

## Как собрать прототип

Клонируйте ветку целиком. Сборка использует шрифты и значки из [3D Labs](../design/3d-labs/README.md). Потребуются PowerShell 7.4 или новее, [Rust 1.100.1 для Windows x64 MSVC](rust-toolchain.toml), MSVC и Windows SDK. Выполните из корня репозитория в среде разработки MSVC x64.

```powershell
Set-Location -LiteralPath 'Wumo 2.0'
pwsh -NoProfile -File ./qa/Check.ps1
pwsh -NoProfile -File ./qa/Build-M1.ps1 -Check -Package preview-local
pwsh -NoProfile -File ./qa/Test-Miniature.ps1 -Package preview-local -Run local-ui01
```

Для первого запуска Cargo потребуется получить зависимости. При повторной проверке выберите свободное имя вместо `local-ui01`. Готовое окно запускается из `artifacts/m1/preview-local/Wumo.exe`. Оставьте рядом `wumo-render.exe` и папку лицензий.

Каталоги `artifacts/` и `target/` создаются локально. Ссылки на сборки, журналы и снимки в отчётах относятся к конкретным локальным прогонам. Для сравнения с 1.1.0 используйте [план M0](PLANS.md) и [исходники 1.x](../Wumo%201.0/README.md).
