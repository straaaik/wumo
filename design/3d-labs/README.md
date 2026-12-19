# 3D Labs · Комплект дизайна 1.0

[Открыть галерею](index.html) · [Мастер-промт](MASTER-PROMPT.md) · [Анимации](MOTION.md) · [Тема JSON](tokens.json) · [Тема CSS](tokens.css)

Комплект фиксирует стиль завершённых экранов 3D Labs для других приложений. Основной документ можно использовать отдельно. Для более точного воспроизведения передай исполнителю всю папку `3d-labs`.

## Как воспользоваться

**В проекте с Codex.** Положи папку в `design/`. Скопируй этот запрос и замени последнюю строку своей задачей.

> Прочитай design/3d-labs/MASTER-PROMPT.md. Используй tokens.json, MOTION.md и подходящие снимки из screens в этой же папке. Открой эталоны перед началом и сравни с результатом после реализации. Сохрани прикладную логику. Укажи, что удалось проверить.
>
> Задача — переделай окно выбора форматов Wumo на Windows. Нужны поиск, список расширений, переключатели, настройки выделенного формата и предпросмотр модели. Покажи пустую выдачу и ошибку просмотра.

**В чате без доступа к файлам проекта.** Открой `index.html` в браузере и нажми **[ Скопировать промт ]**. Вставь текст в чат, добавь задание с названием приложения, платформой и ожидаемым результатом. Если чат принимает изображения, приложи два-три близких по задаче PNG из `screens/`. Можно также скопировать [исходный текст](MASTER-PROMPT.md). В промт уже включены основные параметры стиля и эффектов.

**Для ручного сравнения.** Распакуй архив целиком, сохрани структуру папок и открой [index.html](index.html). Сервер, вход в 3D Labs, Node.js и интернет для просмотра не требуются. Клавиши ← и → меняют снимок. Клик по изображению переключает масштаб 1:1, Esc закрывает диалог или возвращает к обзору. Красный кружок возвращает к обзору, жёлтый сворачивает список, зелёный разворачивает область. Наведи курсор на неактивный пункт, чтобы увидеть перебор букв. В палитре нажми на цвет для копирования HEX.

## Что сохраняется в каждом продукте

- Ровный тёмный холст без интерактивного и статического фона с точками. Песочный текст, бирюзовые скобки и общие цвета состояний.
- Inter и JetBrains Mono с кириллицей. Плотность исходника, включая 10–12 px для малых подписей и таблиц. Учитывается системный масштаб и читаемость.
- В основной шапке три работающих кружка и `ПРИЛОЖЕНИЕ // РАЗДЕЛ`. Положение навигации и набор статусов зависят от продукта.
- В диалогах слева серый кружок закрытия. Второй доступен только для сворачивания с восстановлением. Крестика справа нет.
- Светлая бумага только у документов и итоговых расчётов. Перфорация, вырезы и штрихкод применяются по смыслу.
- У соответствующих компонентов сохраняются эффекты сайта, включая навигацию, сводки, ввод, раскрытие строк, формы, загрузку и перелистывание. Учитывается системное уменьшение движения.

## Как выбирать эталоны

| Сценарий | Снимки |
|---|---|
| Реестр, каталог, поиск и фильтры | [Заказы](screens/full-orders.png) · [Товары](screens/full-products.png) |
| Редактор с результатом | [Калькулятор](screens/full-calculator.png) · [окно 1100 px](screens/calc-compact.png) |
| Большое окно и сложные элементы ввода | [Новый заказ](screens/new-order.png) · [выбор из списка](screens/dropdown-order.png) · [окно 980 px](screens/new-order-narrow.png) |
| Разделы одной формы | [Финансы и оплата](screens/order-finance.png) · [сроки и статус](screens/order-dates.png) · [клиент и канал](screens/order-client.png) |
| Простые окна | [Финансовая цель](screens/goal.png) · [профили](screens/profiles.png) |
| Детали объекта | [Строка заказа](screens/order-row.png) · [строка товара](screens/expanded-product.png) · [оборот показателя](screens/flip.png) |
| Граничные состояния | [Пустая таблица](screens/orders.png) · [загрузка](screens/list-products.png) |

Снимки сделаны в локальной версии сайта с отключённым фоновым слоем и скрытыми инструментами разработки. В заполненных таблицах вымышленные примеры из изолированного профиля. Большинство снимков получено при 1440 × 1000, часть захватывает всю высоту страницы. Размер исходного PNG виден в галерее. Содержимое снимков статично. Для поведения компонентов используй [MOTION.md](MOTION.md).

## Подключение в коде

**Web и WebView.** Перенеси `tokens.css` вместе с `fonts/` и подключи CSS один раз. В нём только шрифты и переменные `--labs-*`. Интерфейс галереи отделён в `viewer.css` и `viewer.js`. Пример для поверхности приложения и подписей колонок при базовом размере браузера 16 px.

```css
@import "./design/3d-labs/tokens.css";

.workspace {
  color: var(--labs-sand);
  background: var(--labs-shell);
  border: var(--labs-size-line) solid var(--labs-frame);
  border-radius: var(--labs-radius-default);
  box-shadow: var(--labs-shadow-shell);
  font: var(--labs-type-body);
}

.workspace th {
  font: var(--labs-type-table-head);
  letter-spacing: var(--labs-tracking-table-head);
  text-transform: uppercase;
  color: var(--labs-muted);
  padding: var(--labs-gap-10) var(--labs-gap-12);
}
```

**Rust или другой нативный UI.** Прочитай `tokens.json` при сборке либо перенеси значения в тему выбранной библиотеки. Размеры задаются в логических единицах, масштаб ОС применяется один раз. Используй локальные файлы гарнитур с весами из `font`. Если библиотека не поддерживает переменные шрифты, подготовь статические начертания 400, 500, 600 и 700 и сравни метрики кириллицы. Не подменяй иконки системными символами.

| Ключ | Как читать |
|---|---|
| `color`, `sourceColor` | Цвета sRGB и исходные значения Lab из вычисленных стилей браузера. В CSS при поддержке Lab используются исходные значения. Для нативной темы бери соответствующие HEX |
| `layer` | Пара «базовый цвет, непрозрачность». Базовый цвет может ссылаться на `color` или задаваться HEX. Прозрачность относится к указанному слою |
| `type` | Семейство, кегль, высота строки, вес, разрядка в em. В CSS шрифт и разрядка представлены разными переменными |
| `space`, `size`, `radius`, `breakpoints`, `shadow` | Отступы, размеры, радиусы, точки перестроения и тени. Высоты из образцов можно увеличивать для текста |
| `motion` | Время в мс, кривые Безье, пружины, жесты, параметры наклона, переходов и загрузки |

**Ресурсы.** В [fonts](fonts/) лежат [Inter](fonts/Inter-Variable.ttf) и [JetBrains Mono](fonts/JetBrainsMono-Variable.ttf) с лицензиями [Inter OFL](fonts/Inter-OFL.txt) и [JetBrains Mono OFL](fonts/JetBrainsMono-OFL.txt). В [icons](icons/) — 60 SVG из Lucide React 1.31.0 и [лицензия](icons/LICENSE.txt). Сохрани файлы лицензий при переносе. Для перекраски SVG используй встраивание с `currentColor` или цвет обводки нативного рендерера.

**Исходные примеры.** В [motion-source](motion-source/) находятся 25 фрагментов и файлов компонентов из выбранной версии проекта в формате `.txt`. Это справочные реализации. Для прямого использования понадобятся зависимости и адаптация импортов, темы, состояний и данных. В оригинале задействованы React, Motion, Tailwind, Lucide, NumberFlow и для листов Three.js с html-to-image. Выбор библиотек в новом приложении свободный. В папке нет фонового движка сайта.

## Откуда взяты значения

Основа — [ветка test, снимок 84c49dd от 28 ноября 2026](https://github.com/straaaik/3d_print/tree/84c49ddbfa99e177027f305a81b5ea7925273a24). Координаты и размеры сверены в браузере. Рекомендации для других платформ, расположения навигации, сохранения данных, клавиатуры и масштабирования задают правила переноса.

- [Тема и глобальные переопределения](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/app/globals.css) и [навигация](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/shared/ui/MainNavbar.tsx). Имена классов `white` и `rounded-2xl` в этом проекте дают песочный цвет и радиус 4 px.
- [Калькулятор](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/widgets/Calculator/Calculator.tsx), [стопка документов](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/widgets/Calculator/ReceiptStack.tsx) и [сравнение](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/widgets/Calculator/ComparisonStage.tsx).
- [Товары](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/widgets/ProductsList/components/v2/ProductsV2View.tsx), [таблица товаров](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/widgets/ProductsList/components/v2/ProductsV2Table.tsx), [заказы](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/widgets/Orders/components/v2/OrdersV2View.tsx) и [таблица заказов](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/widgets/Orders/components/v2/OrdersV2Table.tsx).
- [Новый заказ](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/widgets/Orders/components/OrderFormModal.tsx), [элементы формы](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/widgets/Orders/components/OrderFormControls.tsx), [финансовая цель](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/widgets/Orders/components/GoalSettingsModal.tsx) и [общая оболочка диалога](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/shared/ui/CockpitModal.tsx).
- [Переход раздела](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/shared/ui/CockpitContentTransition.tsx) и [загрузка](https://github.com/straaaik/3d_print/blob/84c49ddbfa99e177027f305a81b5ea7925273a24/src/shared/ui/page-transition/PageTransitionProvider.tsx).

При обновлении стиля зафиксируй новую версию источника, сравни изменённые экраны и обнови только согласованные правила. После правок `MASTER-PROMPT.md` или `tokens.json` выполни `node build-css.cjs` из папки комплекта. Скрипт без внешних зависимостей пересоберёт `tokens.css` и `viewer-data.js`. Для обычного использования пересборка не нужна.
