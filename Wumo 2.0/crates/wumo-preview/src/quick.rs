//! Логика быстрого просмотра. Адаптер Проводника предоставляет подтверждённую
//! цель асинхронно. Здесь нет регистрации клавиш и обращений к системному вводу.
use crate::{Frame, MeshFormat, Preview, SIDE, Source, View};
use std::{
    collections::VecDeque,
    fs::File,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use wumo_win::{
    Job,
    local::{self, Entry, Version},
};

const MAX_CACHE: usize = 16 << 20;
const IDLE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Space,
    Key(u16),
    Mouse(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Context {
    Desktop,
    Explorer { window: usize, tab: usize },
    Editing,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Small = 256,
    Medium = 384,
    Normal = 512,
    Large = 768,
    ExtraLarge = 1024,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub thumbnails: bool,
    pub quick: bool,
    pub binding: Trigger,
    pub size: Size,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            thumbnails: true,
            quick: false,
            binding: Trigger::Space,
            size: Size::Normal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    Selected,
    UnderPointer { x: i32, y: i32 },
}

/// Уникален для одного удержания, в том числе при повторном нажатии той же клавиши.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket {
    serial: u64,
    pub context: Context,
    pub aim: Aim,
}

#[derive(Clone, Debug)]
pub struct LocalModel {
    path: PathBuf,
    pub(crate) format: MeshFormat,
    pub(crate) version: Version,
    change: Option<Arc<local::DirectoryChange>>,
}
impl PartialEq for LocalModel {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path && self.format == other.format && self.version == other.version
    }
}
impl Eq for LocalModel {}
impl LocalModel {
    pub(crate) fn cacheable(&self) -> bool {
        self.version.cacheable() && self.change.as_ref().is_some_and(|guard| guard.unchanged())
    }
    pub(crate) fn open(&self) -> Result<File, &'static str> {
        local::open_checked(&self.path, self.version).map_err(|_| "Файл изменился или недоступен")
    }
    pub(crate) fn verify(&self) -> Result<(), &'static str> {
        if local::inspect(&self.path).ok() == Some(Entry::File(self.version)) {
            Ok(())
        } else {
            Err("Файл изменился во время загрузки")
        }
    }
}

#[derive(Clone, Debug)]
pub struct Details {
    pub path: PathBuf,
    pub bytes: Option<u64>,
    pub reason: &'static str,
}

#[derive(Debug)]
enum Target {
    None,
    Info(Details),
    Model(LocalModel),
}

pub struct Resolution {
    ticket: Ticket,
    target: Target,
}

impl Ticket {
    /// Выполняется вне потока ввода. Адаптер передаёт ровно одно подтверждённое
    /// имя или пустой результат. Множественное выделение не сокращаем до первого.
    pub fn resolve(
        self,
        context: Context,
        aim: Aim,
        paths: &[PathBuf],
        enabled: bool,
    ) -> Resolution {
        Resolution {
            ticket: self,
            target: self.target(context, aim, paths, enabled),
        }
    }

    fn target(&self, context: Context, aim: Aim, paths: &[PathBuf], enabled: bool) -> Target {
        let [path] = paths else { return Target::None };
        if self.context != context || self.aim != aim || !path.is_absolute() {
            return Target::None;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return Target::None;
        };
        if wumo_core::lookup(&format!(".{ext}")).is_none() {
            return Target::None;
        }
        let info = |bytes, reason| {
            Target::Info(Details {
                path: path.clone(),
                bytes,
                reason,
            })
        };
        let version = match local::inspect(path) {
            Ok(Entry::Folder) => return Target::None,
            Ok(Entry::Offline) => return info(None, "Файл недоступен локально"),
            Ok(Entry::File(version)) => version,
            Err(_) => return info(None, "Не удалось получить свойства файла"),
        };
        let details = |reason| info(Some(version.bytes), reason);
        if !enabled {
            return details("Формат выключен");
        }
        if version.bytes == 0 {
            return details("Файл пуст");
        }
        let format = match MeshFormat::for_input(ext.as_bytes(), version.bytes) {
            Ok(format) => format,
            Err(error) => return details(error.message()),
        };
        Target::Model(LocalModel {
            path: path.clone(),
            format,
            version,
            change: local::DirectoryChange::for_file(path).map(Arc::new),
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Key {
    model: LocalModel,
    view: View,
    size: Size,
}

#[derive(Default)]
struct Cache {
    recent: VecDeque<(Key, Arc<[u8]>, bool)>,
    used: usize,
}
impl Cache {
    fn get(&mut self, key: &Key) -> Option<(Arc<[u8]>, bool)> {
        let i = self
            .recent
            .iter()
            .position(|(k, ..)| k == key && k.model.cacheable())?;
        let hit = self.recent.remove(i)?;
        let pixels = (hit.1.clone(), hit.2);
        self.recent.push_front(hit);
        Some(pixels)
    }

    fn put(&mut self, key: Key, pixels: Arc<[u8]>, embedded: bool) {
        if !key.model.cacheable() || pixels.len() > MAX_CACHE {
            return;
        }
        self.recent.retain(|(old, bytes, _)| {
            let keep = old != &key
                && (old.model.path != key.model.path || old.model.version == key.model.version);
            if !keep {
                self.used -= bytes.len();
            }
            keep
        });
        while self.used > MAX_CACHE - pixels.len() {
            if let Some((_, evicted, _)) = self.recent.pop_back() {
                self.used -= evicted.len();
            } else {
                break;
            }
        }
        self.used += pixels.len();
        self.recent.push_front((key, pixels, embedded));
    }
}

#[derive(Debug)]
pub enum Update {
    /// Пользователь отпустил клавишу, сменил вкладку или цель не подтверждена.
    Closed,
    Waiting,
    Info(Details),
    Image {
        /// Сторона окна. Адаптер масштабирует буфер SIDE × SIDE.
        size: Size,
        rgba: Arc<[u8]>,
        cached: bool,
    },
}

struct Held {
    ticket: Ticket,
    key: Option<Key>,
    expected: Option<u32>,
    opened: bool,
    embedded: bool,
    view: View,
    resolved: bool,
}

pub struct QuickPreview {
    settings: Settings,
    serial: u64,
    held: Option<Held>,
    cache: Cache,
    preview: Preview,
    ready: Arc<Mutex<Option<Frame>>>,
}

impl QuickPreview {
    /// notify только будит цикл интерфейса. Сам кадр забирает poll на потоке владельца.
    pub fn new(worker: PathBuf, settings: Settings, notify: impl Fn() + Send + 'static) -> Self {
        let ready = Arc::new(Mutex::new(None));
        let next = ready.clone();
        let preview = Preview::with_idle(
            move |frame| {
                *next.lock().unwrap() = Some(frame);
                notify();
            },
            move || Ok((worker.clone(), Job::new()?)),
            IDLE,
        );
        Self {
            settings,
            serial: 0,
            held: None,
            cache: Cache::default(),
            preview,
            ready,
        }
    }

    pub fn configure(&mut self, settings: Settings) {
        if self.settings != settings {
            self.close();
            self.cache = Cache::default();
            self.settings = settings;
        }
    }

    /// Выдаёт задание на определение цели. Само нажатие не подавляется.
    pub fn press(
        &mut self,
        trigger: Trigger,
        context: Context,
        pointer: (i32, i32),
    ) -> Option<Ticket> {
        if !self.settings.quick
            || !self.settings.thumbnails
            || self.held.is_some()
            || trigger != self.settings.binding
            || matches!(context, Context::Editing | Context::Other)
        {
            return None;
        }
        self.serial = self.serial.wrapping_add(1);
        let aim = if trigger == Trigger::Space {
            Aim::Selected
        } else {
            Aim::UnderPointer {
                x: pointer.0,
                y: pointer.1,
            }
        };
        let ticket = Ticket {
            serial: self.serial,
            context,
            aim,
        };
        self.held = Some(Held {
            ticket,
            key: None,
            expected: None,
            opened: false,
            embedded: false,
            view: View::default(),
            resolved: false,
        });
        Some(ticket)
    }

    pub fn release(&mut self, trigger: Trigger) -> bool {
        if self.settings.binding != trigger || self.held.is_none() {
            return false;
        }
        self.close();
        true
    }

    pub fn close(&mut self) {
        self.held = None;
        self.preview.cancel_hold();
        *self.ready.lock().unwrap() = None;
    }

    /// None означает устаревший ответ. Такой ответ не закрывает более новый просмотр.
    pub fn resolved(
        &mut self,
        resolution: Resolution,
        context: Context,
        view: View,
    ) -> Option<Update> {
        let Resolution { ticket, target } = resolution;
        let held = self.held.as_mut()?;
        if ticket != held.ticket || held.resolved {
            return None;
        }
        held.resolved = true;
        if ticket.context != context {
            self.close();
            return Some(Update::Closed);
        }
        let model = match target {
            Target::None => {
                self.close();
                return Some(Update::Closed);
            }
            Target::Info(details) => return Some(Update::Info(details)),
            Target::Model(model) => model,
        };
        let size = self.settings.size;
        // Для удержания пробела нужна вращаемая сборка. Если доступна
        // только обложка, рендер сообщит это при подтверждении кадра.
        let view = if model.format == MeshFormat::ThreeMf && ticket.aim == Aim::Selected {
            View {
                prefer_embedded: false,
                ..view
            }
        } else {
            view
        };
        let key = Key { model, view, size };
        held.view = view;
        held.key = Some(key.clone());
        if let Some((rgba, embedded)) = self.cache.get(&key) {
            held.embedded = embedded;
            return Some(Update::Image {
                size,
                rgba,
                cached: true,
            });
        }
        self.preview.resume();
        held.expected = Some(self.preview.open(Source::Checked(key.model), view));
        held.opened = true;
        Some(Update::Waiting)
    }

    /// При потере активной вкладки вызывается сразу, не ждёт ответа рендера.
    pub fn context_changed(&mut self, context: Context) -> bool {
        if self
            .held
            .as_ref()
            .is_some_and(|h| h.ticket.context != context)
        {
            self.close();
            return true;
        }
        false
    }

    pub fn poll(&mut self, context: Context) -> Option<Update> {
        if self.context_changed(context) {
            return Some(Update::Closed);
        }
        let frame = self.ready.lock().unwrap().take()?;
        let held = self.held.as_mut()?;
        if held.expected != Some(frame.id) {
            return None;
        }
        held.expected = None;
        let key = held.key.as_ref()?;
        let rgba: Arc<[u8]> = match frame.rgba {
            Ok(bytes) if bytes.len() == (SIDE * SIDE * 4) as usize => bytes.into(),
            result => {
                let info = Details {
                    path: key.model.path.clone(),
                    bytes: Some(key.model.version.bytes),
                    reason: result.err().unwrap_or("Повреждён кадр"),
                };
                held.key = None;
                self.preview.pause();
                return Some(Update::Info(info));
            }
        };
        held.embedded = frame.embedded;
        if key.view == held.view {
            self.cache.put(key.clone(), rgba.clone(), frame.embedded);
        }
        Some(Update::Image {
            size: key.size,
            rgba,
            cached: false,
        })
    }

    /// Указаны абсолютные значения, масштаб в процентах. Кэшированный кадр
    /// обходится без процесса до первого движения. Кадры всегда полного качества.
    pub fn camera(&mut self, yaw: i32, pitch: i32, zoom: i32) -> bool {
        let Some(held) = self.held.as_mut() else {
            return false;
        };
        if held.ticket.aim != Aim::Selected {
            return false;
        }
        let Some(key) = &held.key else { return false };
        if held.embedded || key.model.format.image_only() {
            return false;
        }
        let next = View {
            yaw: yaw.rem_euclid(360),
            pitch: pitch.clamp(-90, 90),
            zoom: zoom.clamp(35, 400),
            ..key.view
        };
        if next == held.view {
            return false;
        }
        held.view = next;
        held.expected = Some(if held.opened {
            self.preview.redraw(next)
        } else {
            self.preview.resume();
            held.opened = true;
            self.preview.open(Source::Checked(key.model.clone()), next)
        });
        true
    }

    pub fn cache_bytes(&self) -> usize {
        self.cache.used
    }
}

#[cfg(test)]
mod tests;
