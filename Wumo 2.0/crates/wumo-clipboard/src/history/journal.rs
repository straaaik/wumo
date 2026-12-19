//! Подготовка журнала отдельно от публикации. Вызывающая сторона выполняет
//! ввод-вывод и DPAPI в рабочем потоке. Ядро никогда не открывает файл.
use super::{Category, LoadTicket, Policy, Store};
use crate::wsc1::{self, COUNT_LIMIT, Entry, Error, FILE_LIMIT};

#[derive(Debug, PartialEq, Eq)]
pub enum Failure<E> {
    Structure(Error),
    Adapter(E),
}

struct Plain(Vec<u8>);
impl Drop for Plain {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

/// Возможен только полностью проверенный набор или ошибка без публикации.
pub struct Batch {
    ticket: LoadTicket,
    staged: Store,
}

impl Batch {
    /// None означает подтверждённое отсутствие файла. Ошибку открытия нельзя
    /// передавать как пустой результат. Пустой файл отличается от отсутствующего.
    pub fn decode<E>(
        ticket: LoadTicket,
        data: Option<&[u8]>,
        cutoff: Option<i64>,
        mut unprotect: impl FnMut(&[u8]) -> Result<Vec<u8>, E>,
        mut describe: impl FnMut(&Entry<'_>) -> Result<(Category, Vec<u8>), E>,
    ) -> Result<Self, Failure<E>> {
        let mut staged = Store::default();
        staged.configure(Policy {
            enabled: true,
            keep: true,
            ..Policy::default()
        });
        if let Some(data) = data {
            let blocks = wsc1::protected_blocks(data).map_err(Failure::Structure)?;
            for block in blocks {
                let plain = Plain(unprotect(block).map_err(Failure::Adapter)?);
                let entry = Entry::parse(&plain.0).map_err(Failure::Structure)?;
                if cutoff.is_some_and(|t| entry.time_binary <= t) {
                    continue;
                }
                let (category, thumbnail) = describe(&entry).map_err(Failure::Adapter)?;
                staged
                    .import(staged.begin_load(), entry, thumbnail, category, cutoff)
                    .map_err(Failure::Structure)?;
            }
        }
        Ok(Self { ticket, staged })
    }

    /// Повторяем отсечение при публикации. Записи, скопированные пользователем
    /// за время расшифровки, имеют приоритет при совпадении ключа.
    pub fn publish(mut self, store: &mut Store, cutoff: Option<i64>) -> Result<bool, Error> {
        if store.revision != self.ticket.0
            || store.delete_pending
            || !store.policy.enabled
            || !store.policy.keep
            || store.loaded
        {
            return Ok(false);
        }
        // После резервирования отсутствуют операции, способные прервать слияние.
        store
            .cards
            .try_reserve(COUNT_LIMIT + 1)
            .map_err(|_| Error::Memory)?;
        for card in self.staged.cards.drain(..) {
            if cutoff.is_some_and(|t| card.time_binary <= t)
                || store
                    .cards
                    .iter()
                    .any(|c| c.kind == card.kind && c.key == card.key)
            {
                continue;
            }
            store.insert_card(card, None, true);
        }
        store.loaded = true;
        Ok(true)
    }
}

/// Действия передаются только на заключительный шаг под единственным владельцем
/// записи. Неподготовленная, просроченная или отменённая запись сюда не попадает.
pub enum Change<'a> {
    Delete,
    Replace(&'a [u8]),
}

pub struct Save {
    revision: u64,
    protected: Option<Vec<u8>>,
}

impl Save {
    /// До успешной загрузки или подтверждения отсутствия файла обычная запись
    /// запрещена. Явная очистка имеет приоритет над ожидающим сохранением.
    pub fn prepare<E>(
        store: &Store,
        mut protect: impl FnMut(&[u8]) -> Result<Vec<u8>, E>,
    ) -> Result<Option<Self>, Failure<E>> {
        let revision = store.save_revision;
        if store.delete_pending {
            return Ok(Some(Self {
                revision,
                protected: None,
            }));
        }
        if !store.loaded || !store.policy.enabled || !store.policy.keep {
            return Ok(None);
        }
        let mut blocks = Vec::with_capacity(store.cards.len());
        let mut room = FILE_LIMIT - 8;
        for card in &store.cards {
            let cipher = protect(&card.raw).map_err(Failure::Adapter)?;
            room = room
                .checked_sub(4)
                .and_then(|n| n.checked_sub(cipher.len()))
                .ok_or(Failure::Structure(Error::Limit))?;
            blocks.push(cipher);
        }
        let protected = if blocks.is_empty() {
            None
        } else {
            let refs: Vec<_> = blocks.iter().map(Vec::as_slice).collect();
            Some(wsc1::wrap_protected(&refs).map_err(Failure::Structure)?)
        };
        Ok(Some(Self {
            revision,
            protected,
        }))
    }

    /// Ошибка удаления возвращается вызывающему коду, а запрет загрузки
    /// сохраняется до подтверждённого удаления. Для повтора нужен свежий Save.
    pub fn commit<E>(
        self,
        store: &mut Store,
        apply: impl FnOnce(Change<'_>) -> Result<(), E>,
    ) -> Result<bool, E> {
        if store.save_revision != self.revision {
            return Ok(false);
        }
        match self.protected.as_deref() {
            None => {
                store.delete_pending = true;
                apply(Change::Delete)?;
                store.delete_pending = false;
                store.loaded = store.policy.enabled && store.policy.keep;
            }
            Some(data) => apply(Change::Replace(data))?,
        }
        store.save_revision = store.save_revision.wrapping_add(1);
        Ok(true)
    }
}
