//! Правила истории, независимо от подписки Windows, UI и защиты журнала.
//! Карточка владеет данными. Указатели на буфер источника не сохраняются.
use crate::wsc1::{COUNT_LIMIT, Entry, Error, Format, ITEM_LIMIT, Kind};
pub mod journal;

pub use wumo_core::privacy::{Category, Policy, SourcePermission};

/// Сумма соответствует ClipboardItem.Size в 1.x. Размер превью — фактические
/// байты декодированного BGRA. Внутренние ключи и имена форматов не учитываются.
fn retained(entry: &Entry<'_>, thumbnail: &[u8]) -> Result<usize, Error> {
    let strings = [entry.label, entry.preview]
        .into_iter()
        .chain(entry.paths.iter().copied());
    let mut sizes = strings
        .map(|s| s.encode_utf16().count().saturating_mul(2))
        .chain(entry.parts.iter().map(|p| p.data.len()));
    sizes
        .try_fold(thumbnail.len(), usize::checked_add)
        .filter(|&n| n <= ITEM_LIMIT)
        .ok_or(Error::Limit)
}

pub struct Card {
    raw: Vec<u8>,
    thumbnail: Vec<u8>,
    category: Category,
    size: usize,
    kind: Kind,
    key: String,
    time_binary: i64,
    copies: i32,
}

impl Card {
    pub fn entry(&self) -> Result<Entry<'_>, Error> {
        Entry::parse(&self.raw)
    }

    pub fn thumbnail(&self) -> &[u8] {
        &self.thumbnail
    }

    pub fn category(&self) -> Category {
        self.category
    }

    fn same(&self, entry: &Entry<'_>) -> bool {
        self.kind == entry.kind && self.key == entry.key
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        self.raw.fill(0);
        self.thumbnail.fill(0);
    }
}

#[derive(Default)]
pub struct Store {
    cards: Vec<Card>,
    bytes: usize,
    revision: u64,
    policy: Policy,
    settings_revision: u64,
    save_revision: u64,
    delete_pending: bool,
    loaded: bool,
}

/// Ожидающий импорт не должен возвращать очищенные пользователем записи.
#[derive(Clone, Copy)]
pub struct LoadTicket(u64);

/// Разрешение только на одну начатую операцию с известной версией буфера.
pub struct Capture {
    settings: u64,
    revision: u64,
    sequence: u32,
    permission: SourcePermission,
}

impl Store {
    pub fn cards(&self) -> &[Card] {
        &self.cards
    }
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn configure(&mut self, policy: Policy) {
        self.settings_revision = self.settings_revision.wrapping_add(1);
        let kept = self.policy.enabled && self.policy.keep;
        if kept && !(policy.enabled && policy.keep) {
            self.delete_pending = true;
            self.loaded = false;
            self.invalidate();
        }
        self.policy = policy;
        if !self.policy.enabled {
            self.clear();
        }
    }

    pub fn begin_capture(
        &self,
        sequence: u32,
        own: bool,
        permission: SourcePermission,
    ) -> Option<Capture> {
        if !self.policy.enabled || own || permission != SourcePermission::Allowed {
            return None;
        }
        Some(Capture {
            settings: self.settings_revision,
            revision: self.revision,
            sequence,
            permission,
        })
    }

    pub fn finish_capture(
        &mut self,
        capture: Capture,
        sequence: u32,
        entry: Entry<'_>,
        thumbnail: Vec<u8>,
        category: Option<Category>,
    ) -> Result<bool, Error> {
        if capture.settings != self.settings_revision
            || capture.revision != self.revision
            || capture.sequence != sequence
            || !self.policy.allows(category, capture.permission)
        {
            return Ok(false);
        }
        let Some(category) = category else {
            return Ok(false);
        };
        self.insert(entry, thumbnail, category, false)
    }

    pub fn begin_load(&self) -> LoadTicket {
        LoadTicket(self.revision)
    }

    /// При загрузке игнорируем устаревшие снимки и уже захваченные записи.
    /// Вызывающая сторона передаёт записи от новых к старым, время в UTC.
    fn import(
        &mut self,
        ticket: LoadTicket,
        entry: Entry<'_>,
        thumbnail: Vec<u8>,
        category: Category,
        cutoff: Option<i64>,
    ) -> Result<bool, Error> {
        if !self.policy.enabled
            || !self.policy.keep
            || self.delete_pending
            || ticket.0 != self.revision
            || cutoff.is_some_and(|t| entry.time_binary <= t)
            || self.cards.iter().any(|c| c.same(&entry))
        {
            return Ok(false);
        }
        self.insert(entry, thumbnail, category, true)
    }

    fn insert(
        &mut self,
        mut entry: Entry<'_>,
        thumbnail: Vec<u8>,
        category: Category,
        older: bool,
    ) -> Result<bool, Error> {
        // HistoryWidget записывает DateTime.UtcNow. Другой Kind нужно сначала
        // нормализовать во внешнем адаптере, иначе побитовое сравнение неверно.
        const UTC: i64 = 1 << 62;
        const MAX_TICKS: i64 = 3_155_378_975_999_999_999;
        if entry.kind != category.kind()
            || !(UTC..=UTC + MAX_TICKS).contains(&entry.time_binary)
            || !thumbnail.len().is_multiple_of(4)
        {
            return Err(Error::Invalid);
        }
        let size = retained(&entry, &thumbnail)?;
        let previous = self.cards.iter().position(|c| c.same(&entry));
        if !older {
            entry.copies = previous.map_or(1, |i| self.cards[i].copies.saturating_add(1));
        }
        let card = Card {
            raw: entry.to_plain_bytes()?,
            thumbnail,
            category,
            size,
            kind: entry.kind,
            key: entry.key.to_owned(),
            time_binary: entry.time_binary,
            copies: entry.copies,
        };
        // Не вытесняем предыдущую карточку при ошибке подготовки новой.
        self.cards.try_reserve(1).map_err(|_| Error::Memory)?;
        Ok(self.insert_card(card, previous, older))
    }

    fn insert_card(&mut self, card: Card, previous: Option<usize>, older: bool) -> bool {
        self.save_revision = self.save_revision.wrapping_add(1);
        if let Some(i) = previous {
            self.bytes -= self.cards.remove(i).size;
        }
        let at = if older {
            self.cards
                .iter()
                .position(|c| c.time_binary < card.time_binary)
                .unwrap_or(self.cards.len())
        } else {
            0
        };
        self.bytes += card.size;
        self.cards.insert(at, card);
        while self.cards.len() > COUNT_LIMIT || self.bytes > ITEM_LIMIT {
            self.bytes -= self.cards.pop().unwrap().size;
        }
        at < self.cards.len()
    }

    fn invalidate(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.save_revision = self.save_revision.wrapping_add(1);
    }

    pub fn clear(&mut self) {
        self.invalidate();
        self.delete_pending |= self.policy.enabled && self.policy.keep;
        self.cards.clear();
        self.bytes = 0;
    }

    pub fn expire(&mut self, cutoff: i64) {
        self.invalidate();
        self.cards.retain(|card| card.time_binary > cutoff);
        self.bytes = self.cards.iter().map(|c| c.size).sum();
    }

    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.cards.len() {
            return false;
        }
        self.invalidate();
        self.bytes -= self.cards.remove(index).size;
        true
    }
}

// Поиск без создания второй полной копии текста в нижнем регистре.
// Префиксная таблица позволяет искать за один проход даже в длинном CF_UNICODETEXT.
pub struct Search {
    category: Option<Category>,
    needle: Vec<char>,
    prefix: Vec<usize>,
}

impl Search {
    pub fn new(category: Option<Category>, query: &str) -> Self {
        let needle: Vec<_> = query.chars().flat_map(char::to_lowercase).collect();
        let mut prefix = vec![0; needle.len()];
        for i in 1..needle.len() {
            let mut j = prefix[i - 1];
            while j > 0 && needle[i] != needle[j] {
                j = prefix[j - 1];
            }
            prefix[i] = j + usize::from(needle[i] == needle[j]);
        }
        Self {
            category,
            needle,
            prefix,
        }
    }

    fn contains(&self, chars: impl Iterator<Item = char>) -> bool {
        let mut j = 0;
        for c in chars.flat_map(char::to_lowercase) {
            while j > 0 && c != self.needle[j] {
                j = self.prefix[j - 1];
            }
            if c == self.needle[j] {
                j += 1;
                if j == self.needle.len() {
                    return true;
                }
            }
        }
        false
    }

    pub fn matches(&self, card: &Card) -> Result<bool, Error> {
        if self
            .category
            .is_some_and(|category| category != card.category)
        {
            return Ok(false);
        }
        if self.needle.is_empty() {
            return Ok(true);
        }
        let entry = card.entry()?;
        if [entry.label, entry.preview]
            .into_iter()
            .chain(entry.paths.iter().copied())
            .any(|s| self.contains(s.chars()))
        {
            return Ok(true);
        }
        if entry.kind != Kind::Text {
            return Ok(false);
        }
        for part in entry.parts {
            if matches!(
                part.format,
                Format::Standard(13) | Format::Named("UniformResourceLocatorW")
            ) {
                let units = part
                    .data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_le_bytes)
                    .take_while(|&n| n != 0);
                if self.contains(
                    char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)),
                ) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests;
