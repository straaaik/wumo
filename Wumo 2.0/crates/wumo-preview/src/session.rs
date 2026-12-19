#[cfg(any(test, feature = "model-files"))]
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use wumo_core::ipc::{CONFIRM, CONFIRMED, FRAME, OPEN, OPEN_EXT, header};
use wumo_core::ipc::{CONFIRM_SOURCE, CONFIRMED_MESH, CONFIRMED_PICTURE};
use wumo_core::{MeshFormat, ipc::RenderError};
use wumo_win::{Job, Worker};

pub const SIDE: u32 = 512;
pub const LIMIT: u64 = wumo_core::STL_LIMIT;
pub const DEMO: &[u8] = include_bytes!("demo.stl");
const PIXELS: u32 = SIDE * SIDE * 4;

#[derive(Clone, Debug, Default)]
pub enum Source {
    #[default]
    Sample,
    #[cfg(any(test, feature = "model-files"))]
    Path(PathBuf),
    #[cfg(feature = "model-files")]
    Checked(super::quick::LocalModel),
    #[cfg(test)]
    Metered(Arc<std::sync::atomic::AtomicUsize>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub yaw: i32,
    pub pitch: i32,
    pub light: i32,
    pub margin: i32,
    pub zoom: i32,
    pub color: u32,
    pub original: bool,
    pub prefer_embedded: bool,
}
impl View {
    fn validate(self) -> Result<(), &'static str> {
        if !(-180..=360).contains(&self.yaw)
            || !(-90..=90).contains(&self.pitch)
            || !(35..=400).contains(&self.zoom)
            || !(0..=100).contains(&self.light)
            || !(0..=35).contains(&self.margin)
            || self.color > 0xffffff
        {
            return Err("Ошибка параметров кадра");
        }
        Ok(())
    }
}

impl Default for View {
    fn default() -> Self {
        Self {
            yaw: 35,
            pitch: 25,
            light: 65,
            margin: 12,
            zoom: 100,
            color: 0x75f2bf,
            original: false,
            prefer_embedded: true,
        }
    }
}

#[derive(Debug)]
pub struct Frame {
    pub id: u32,
    pub bytes: u64,
    pub embedded: bool,
    pub rgba: Result<Vec<u8>, &'static str>,
}

struct Request {
    id: u32,
    generation: u32,
    source: Arc<Source>,
    view: View,
}
#[derive(Default)]
struct Active {
    pending: Option<Request>,
    paused: bool,
    closed: bool,
    job: Option<Job>,
    generation: u32,
}

pub struct Preview {
    wake: mpsc::SyncSender<()>,
    current: Arc<Mutex<Active>>,
    source: Arc<Source>,
    id: u32,
    generation: u32,
}

impl Preview {
    #[cfg(all(test, feature = "model-files"))]
    pub(crate) fn active_job(&self) -> Option<Job> {
        self.current.lock().unwrap().job.clone()
    }

    pub fn new(worker: PathBuf, notify: impl Fn(Frame) + Send + 'static) -> Self {
        Self::with_worker_factory(notify, move || Ok((worker.clone(), Job::new()?)))
    }

    fn with_worker_factory(
        notify: impl Fn(Frame) + Send + 'static,
        create_worker: impl FnMut() -> io::Result<(PathBuf, Job)> + Send + 'static,
    ) -> Self {
        Self::with_idle(notify, create_worker, Duration::from_secs(15))
    }

    pub(crate) fn with_idle(
        notify: impl Fn(Frame) + Send + 'static,
        mut create_worker: impl FnMut() -> io::Result<(PathBuf, Job)> + Send + 'static,
        idle: Duration,
    ) -> Self {
        // В канале только сигнал. Новое положение заменяет ожидающий запрос
        // даже пока фоновый поток занят блокирующим вызовом.
        let (wake, rx) = mpsc::sync_channel(1);
        let current = Arc::new(Mutex::new(Active::default()));
        let copy = current.clone();
        thread::spawn(move || {
            let mut session: Option<Session> = None;
            let mut generation = 0;
            loop {
                let signal = if session.is_some() {
                    rx.recv_timeout(idle)
                } else {
                    rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
                };
                match signal {
                    Ok(()) => (),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        session = None;
                        copy.lock().unwrap().job = None;
                        continue;
                    }
                    Err(_) => break,
                }
                let request = {
                    let mut active = copy.lock().unwrap();
                    if active.closed {
                        return;
                    }
                    if active.paused {
                        drop(active);
                        session = None;
                        continue;
                    }
                    let Some(request) = active.pending.take() else {
                        continue;
                    };
                    request
                };
                if generation != request.generation {
                    session = None;
                    generation = request.generation;
                }
                let id = request.id;
                let rgba = (|| {
                    if session.is_none() {
                        let (worker, job) =
                            create_worker().map_err(|_| "Не удалось создать задание Windows")?;
                        {
                            let mut active = copy.lock().unwrap();
                            if active.closed || active.paused || active.generation != generation {
                                return Err("Загрузка отменена");
                            }
                            active.job = Some(job.clone());
                        }
                        session = Some(Session::new(&worker, job)?);
                    }
                    session
                        .as_mut()
                        .unwrap()
                        .render(&request.source, id, request.view)
                })();
                let bytes = session.as_ref().map_or(0, |s| s.bytes);
                let embedded = session.as_ref().is_some_and(|s| s.embedded);
                if rgba.is_err() {
                    session = None;
                }
                let deliver = {
                    let mut active = copy.lock().unwrap();
                    if session.is_none() {
                        active.job = None;
                    }
                    !active.closed
                        && !active.paused
                        && active.generation == generation
                        && active.pending.is_none()
                };
                if deliver {
                    notify(Frame {
                        id,
                        bytes,
                        embedded,
                        rgba,
                    });
                }
            }
        });
        Self {
            wake,
            current,
            source: Arc::default(),
            id: 0,
            generation: 0,
        }
    }

    fn send(&mut self, source: Option<Source>, view: View) -> u32 {
        self.id = self.id.wrapping_add(1);
        let mut current = self.current.lock().unwrap();
        if let Some(source) = source {
            self.source = Arc::new(source);
            self.generation = self.id;
            current.generation = self.id;
            if let Some(job) = current.job.take() {
                job.terminate();
            }
        }
        current.pending = Some(Request {
            id: self.id,
            generation: self.generation,
            source: self.source.clone(),
            view,
        });
        // Сигнал и новая заявка видны вместе под одной блокировкой.
        if !current.paused {
            let _ = self.wake.try_send(());
        }
        self.id
    }

    /// Прерывает активное задание и снимает прежний запрос. Во время паузы
    /// open/redraw обновляют только отложенный кадр. Если кадр ещё нужен,
    /// владелец заново запрашивает его и меняет ожидаемый id.
    pub fn pause(&mut self) {
        let mut current = self.current.lock().unwrap();
        if current.paused {
            return;
        }
        current.paused = true;
        current.pending = None;
        self.id = self.id.wrapping_add(1);
        self.generation = self.id;
        current.generation = self.id;
        if let Some(job) = current.job.take() {
            job.terminate();
        }
        let _ = self.wake.try_send(());
    }

    /// Сам по себе возврат фокуса не перерисовывает готовое изображение.
    pub fn resume(&mut self) {
        let mut current = self.current.lock().unwrap();
        if !current.paused {
            return;
        }
        current.paused = false;
        if current.pending.is_some() {
            let _ = self.wake.try_send(());
        }
    }

    #[cfg(feature = "model-files")]
    pub(crate) fn cancel_hold(&mut self) {
        self.pause();
        // Снять последнюю ссылку сеанса на путь и сигнал изменения каталога.
        // Повторное удержание всегда подтверждает цель заново.
        self.source = Arc::default();
    }

    pub fn open(&mut self, source: Source, view: View) -> u32 {
        self.send(Some(source), view)
    }
    pub fn redraw(&mut self, view: View) -> u32 {
        self.send(None, view)
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        let mut current = self.current.lock().unwrap();
        current.closed = true;
        current.pending = None;
        if let Some(job) = current.job.take() {
            job.terminate();
        }
    }
}

#[cfg(test)]
mod pressure;
#[cfg(test)]
mod rotation;
#[cfg(test)]
mod stages;

struct Session {
    #[cfg(test)]
    timing: Option<stages::Timing>,
    child: Worker,
    job: Job,
    bytes: u64,
    format: MeshFormat,
    embedded: bool,
}
impl Session {
    fn new(worker: &std::path::Path, job: Job) -> Result<Self, &'static str> {
        let child = Worker::spawn(worker.as_os_str(), job.clone())
            .map_err(|_| "Не удалось запустить изолированный рендер")?;
        Ok(Self {
            #[cfg(test)]
            timing: None,
            child,
            job,
            bytes: 0,
            format: MeshFormat::Stl,
            embedded: false,
        })
    }

    fn render(&mut self, source: &Source, id: u32, view: View) -> Result<Vec<u8>, &'static str> {
        let mut input: Option<Box<dyn Read>> = None;
        if self.bytes == 0 {
            // До этого места успешно создан процесс с атрибутом JOB_LIST.
            match source {
                #[cfg(test)]
                Source::Metered(counter) => {
                    self.bytes = DEMO.len() as u64;
                    input = Some(Box::new(tests::Meter(DEMO, counter.clone())));
                }
                Source::Sample => {
                    self.bytes = DEMO.len() as u64;
                    input = Some(Box::new(DEMO));
                }
                #[cfg(feature = "model-files")]
                Source::Checked(model) => {
                    let file = model.open()?;
                    self.format = model.format;
                    self.bytes = model.version.bytes;
                    input = Some(self.file_input(file)?);
                }
                #[cfg(any(test, feature = "model-files"))]
                Source::Path(path) => {
                    let suffix = path.extension().unwrap_or_default().as_encoded_bytes();
                    self.format = MeshFormat::for_input(suffix, 0).map_err(|error| {
                        if error == RenderError::BadFrame {
                            "Формат модели пока не поддерживается"
                        } else {
                            error.message()
                        }
                    })?;
                    let file = File::open(path).map_err(|_| "Не удалось открыть модель")?;
                    let metadata = file.metadata().map_err(|_| "Не удалось прочитать размер")?;
                    if !metadata.is_file() || metadata.len() == 0 {
                        return Err("Файл пуст или недоступен");
                    }
                    self.bytes = metadata.len();
                    if self.bytes > self.format.limit() {
                        return Err(match self.format {
                            MeshFormat::Stl => "Размер STL превышает 512 МиБ",
                            MeshFormat::Gltf => "Размер JSON glTF превышает 24 МиБ",
                            f if f.limit() == wumo_core::INPUT_LIMIT => {
                                "Размер файла превышает 192 МиБ"
                            }
                            _ => "Размер сетки превышает 128 МиБ",
                        });
                    }
                    input = Some(self.file_input(file)?);
                }
            }
        }
        #[cfg(feature = "model-files")]
        let opening = input.is_some();
        let frame = self.transfer(input, id, view, Instant::now())?;
        #[cfg(feature = "model-files")]
        if let Source::Checked(model) = source
            && (opening || !model.cacheable())
        {
            model.verify()?;
        }
        Ok(frame)
    }

    #[cfg(any(test, feature = "model-files"))]
    fn file_input(&mut self, mut file: File) -> Result<Box<dyn Read>, &'static str> {
        use std::io::{Seek, SeekFrom};
        const EDGE: usize = wumo_core::GCODE_SCAN;
        if self.format != MeshFormat::GCode || self.bytes <= (EDGE * 2 + 1) as u64 {
            return Ok(Box::new(file));
        }
        let mut edges = vec![0; 2 * EDGE + 1];
        file.read_exact(&mut edges[..EDGE])
            .map_err(|_| "Не удалось прочитать начало файла")?;
        file.seek(SeekFrom::Start(self.bytes - (EDGE as u64 + 1)))
            .map_err(|_| "Не удалось перейти к концу файла")?;
        file.read_exact(&mut edges[EDGE..])
            .map_err(|_| "Не удалось прочитать конец файла")?;
        if file
            .metadata()
            .map_err(|_| "Не удалось проверить размер")?
            .len()
            != self.bytes
        {
            return Err("Во время чтения изменился размер файла");
        }
        self.bytes = edges.len() as u64;
        Ok(Box::new(io::Cursor::new(edges)))
    }

    fn transfer(
        &mut self,
        input: Option<Box<dyn Read>>,
        id: u32,
        view: View,
        started: Instant,
    ) -> Result<Vec<u8>, &'static str> {
        view.validate()?;
        let deadline = started + render_budget(if input.is_some() { self.bytes } else { 0 });
        if Instant::now() >= deadline {
            return Err("Время рендера истекло");
        }
        let (finish, watch) = mpsc::channel::<()>();
        let job = self.job.clone();
        let timer = thread::spawn(move || {
            if watch.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                == Err(mpsc::RecvTimeoutError::Timeout)
            {
                job.terminate();
                true
            } else {
                false
            }
        });
        let result = exchange(self, input, id, view);
        drop(finish);
        if timer.join().unwrap_or(true) || Instant::now() >= deadline {
            return Err("Время рендера истекло");
        }
        result.map_err(|_| "Процесс рендера прервал передачу")?
    }
}

/// Общий срок на метаданные, чтение и рендер. Для нового ракурса bytes = 0.
pub fn render_budget(bytes: u64) -> Duration {
    Duration::from_secs(if bytes > 16 << 20 { 15 } else { 5 })
}

/// Одноразовый запрос для конечного источника с известным размером.
pub fn render_stl_stream(
    worker: &std::path::Path,
    input: impl Read + 'static,
    bytes: u64,
    view: View,
) -> Result<Vec<u8>, &'static str> {
    render_stl_stream_from(worker, input, bytes, view, Instant::now())
}

/// Срок начинается до запроса метаданных. Блокирующий источник сам ограничивает
/// ожидание Read. Чтение начинается только после успешного JOB_LIST.
pub fn render_stl_stream_from(
    worker: &std::path::Path,
    input: impl Read + 'static,
    bytes: u64,
    view: View,
    started: Instant,
) -> Result<Vec<u8>, &'static str> {
    render_mesh_stream_from(worker, input, bytes, MeshFormat::Stl, view, started)
}

/// Формат задаёт фабрика миниатюр. Имя файла и путь в процесс не передаются.
pub fn render_mesh_stream_from(
    worker: &std::path::Path,
    input: impl Read + 'static,
    bytes: u64,
    format: MeshFormat,
    view: View,
    started: Instant,
) -> Result<Vec<u8>, &'static str> {
    view.validate()?;
    if bytes == 0 || bytes > format.limit() {
        return Err(if format == MeshFormat::Stl {
            "Размер потока STL вне допустимого диапазона"
        } else {
            "Размер потока модели вне допустимого диапазона"
        });
    }
    let job = Job::new().map_err(|_| "Не удалось создать задание рендера")?;
    let mut session = Session::new(worker, job)?;
    session.format = format;
    session.bytes = bytes;
    session.transfer(Some(Box::new(input)), 1, view, started)
}

// io::copy возвращает ошибки чтения и записи одним путём. Когда отказал
// источник, читать ответ из канала нельзя, процесс ещё ждёт тело сообщения.
struct Upload<'a> {
    pipe: &'a mut std::fs::File,
    failed: bool,
}

impl<'a> Upload<'a> {
    fn new(pipe: &'a mut std::fs::File) -> Self {
        Self {
            pipe,
            failed: false,
        }
    }
}

impl Write for Upload<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let result = self.pipe.write(data);
        self.failed = result
            .as_ref()
            .is_err_and(|e| e.kind() != io::ErrorKind::Interrupted)
            || matches!(result, Ok(0)) && !data.is_empty();
        result
    }
    fn flush(&mut self) -> io::Result<()> {
        self.pipe.flush()
    }
}

// Не даём лишним байтам попасть в начало следующей команды IPC.
fn copy_model(mut input: impl Read, out: &mut impl Write, bytes: u32) -> io::Result<bool> {
    let expected = u64::from(bytes);
    // Ограничиваем чтение до буферизации, чтобы следующий байт не потерялся.
    // Блок соответствует ёмкости канала в wumo-win.
    let mut body = io::BufReader::with_capacity(
        (64 * 1024).min(bytes as usize),
        input.by_ref().take(expected),
    );
    if io::copy(&mut body, out)? != expected {
        return Ok(false);
    }
    Ok(io::copy(&mut input.take(1), &mut io::sink())? == 0)
}

fn exchange(
    session: &mut Session,
    input: Option<Box<dyn Read>>,
    id: u32,
    view: View,
) -> io::Result<Result<Vec<u8>, &'static str>> {
    let child = &mut session.child;
    let bytes = session.bytes as u32;
    let format = session.format;
    #[cfg(test)]
    let timing = session.timing.as_mut();
    #[cfg(test)]
    let start = Instant::now();
    let mut message = Vec::with_capacity(64);
    if input.is_some() {
        let ext = format.extension();
        if ext.len() == 4 {
            message.extend(header(40 + bytes, OPEN, id));
        } else {
            message.extend(header(37 + ext.len() as u32 + bytes, OPEN_EXT, id));
            message.push(ext.len() as u8);
        }
        message.extend(ext);
        message.extend(bytes.to_le_bytes());
    } else {
        message.extend(header(32, FRAME, id));
    }
    for value in [
        view.yaw * 1000,
        view.pitch * 1000,
        view.zoom * 10,
        view.light * 10,
        view.margin * 10,
        SIDE as i32,
        view.color as i32,
        i32::from(view.original)
            | if format == MeshFormat::ThreeMf && !view.prefer_embedded && input.is_some() {
                2
            } else {
                0
            },
    ] {
        message.extend(value.to_le_bytes());
    }
    child.input.write_all(&message)?;
    if let Some(model) = input {
        let mut upload = Upload::new(&mut child.input);
        #[cfg(test)]
        let copy = if timing.as_ref().is_some_and(|t| t.baseline) {
            stages::baseline_copy(model, &mut upload, bytes)
        } else {
            copy_model(model, &mut upload, bytes)
        };
        #[cfg(not(test))]
        let copy = copy_model(model, &mut upload, bytes);
        match copy {
            Ok(true) => (),
            Ok(false) => return Ok(Err("Во время чтения изменился размер файла")),
            // После отказа по заголовку дочерний процесс может уже закрыть
            // вход. Учитываем только подтверждённую ошибку, никогда не кадр.
            Err(_) if upload.failed => {
                return Ok(Err(match decode(&mut child.output, id)? {
                    Err(reason) => reason,
                    Ok(_) => "Процесс рендера прервал передачу",
                }));
            }
            Err(_) => return Ok(Err("Не удалось прочитать данные модели")),
        }
    }
    child.input.flush()?;
    #[cfg(test)]
    let sent = Instant::now();
    let frame = decode(&mut child.output, id)?;
    if frame.is_ok() {
        #[cfg(test)]
        if let Some(timing) = timing {
            timing.confirm(child, id, start, sent)?;
            return Ok(frame);
        }
        // Ответ должен начинаться сразу за последним пикселем, даже если
        // посторонние байты поступают с задержкой. Действует тот же таймер.
        let dual = format == MeshFormat::ThreeMf;
        let op = if dual { CONFIRM_SOURCE } else { CONFIRM };
        child.input.write_all(&header(0, op, id))?;
        child.input.flush()?;
        let mut boundary = [0; 12];
        child.output.read_exact(&mut boundary)?;
        if dual && boundary == header(0, CONFIRMED_PICTURE, id) {
            session.embedded = true;
        } else if boundary == header(0, if dual { CONFIRMED_MESH } else { CONFIRMED }, id) {
            session.embedded = format.image_only();
        } else {
            return Ok(Err("Нарушена граница кадра рендера"));
        }
    }
    Ok(frame)
}

fn decode(input: &mut impl Read, id: u32) -> io::Result<Result<Vec<u8>, &'static str>> {
    let mut words = [0u32; 9];
    for word in &mut words {
        let mut buf = [0; 4];
        input.read_exact(&mut buf)?;
        *word = u32::from_le_bytes(buf);
    }
    let [len, kind, number, status, w, h, stride, format, bytes] = words;
    if number != id || kind != 0x80000001 || format != 1 {
        return Ok(Err("Несовместимый ответ рендера"));
    }
    if status != 0 {
        if [len, w, h, stride, bytes] != [24, 0, 0, 0, 0] {
            return Ok(Err("Повреждён заголовок ошибки"));
        }
        return Ok(Err(RenderError::from_status(status)
            .map_or("Несовместимый ответ рендера", RenderError::message)));
    }
    if [len, w, h, stride, bytes] != [24 + PIXELS, SIDE, SIDE, SIDE * 4, PIXELS] {
        return Ok(Err("Неверный размер кадра"));
    }
    let mut data = vec![0; PIXELS as usize];
    input.read_exact(&mut data)?;
    for pixel in data.as_chunks_mut::<4>().0 {
        if pixel[..3].iter().any(|&v| v > pixel[3]) {
            return Ok(Err("Некорректная прозрачность кадра"));
        }
        pixel.swap(0, 2);
        // Канал хранит предварительно умноженный BGRA. Окно и PNG используют RGBA.
        if let alpha @ 1..=254 = pixel[3] {
            let a = u32::from(alpha);
            for v in &mut pixel[..3] {
                *v = ((u32::from(*v) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Ok(Ok(data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub(super) struct Meter(pub &'static [u8], pub Arc<AtomicUsize>);

    #[test]
    fn invalid_view_never_starts_an_upload() {
        let view = View::default();
        for invalid in [
            View {
                yaw: i32::MAX,
                ..view
            },
            View {
                pitch: i32::MIN,
                ..view
            },
            View { zoom: 401, ..view },
            View { light: 101, ..view },
            View { margin: -1, ..view },
            View {
                color: 0x1000000,
                ..view
            },
        ] {
            assert_eq!(
                render_stl_stream(
                    std::path::Path::new("unused.exe"),
                    DEMO,
                    DEMO.len() as u64,
                    invalid
                )
                .unwrap_err(),
                "Ошибка параметров кадра"
            );
        }
    }

    #[test]
    fn burst_keeps_one_wakeup_and_latest_request_with_its_source() {
        let (wake, ready) = mpsc::sync_channel(1);
        let mut preview = Preview {
            wake,
            current: Arc::default(),
            source: Arc::default(),
            id: 0,
            generation: 0,
        };
        let view = View::default();
        preview.open(Source::Sample, view);
        let path = PathBuf::from("последняя.STL");
        let generation = preview.open(Source::Path(path.clone()), view);
        for i in 0..100_000 {
            preview.redraw(View {
                yaw: i % 360,
                ..view
            });
        }
        let active = preview.current.lock().unwrap();
        let request = active.pending.as_ref().unwrap();
        assert!(matches!(&*request.source, Source::Path(p) if p == &path));
        assert_eq!(request.generation, generation);
        assert_eq!(request.id, generation + 100_000);
        assert_eq!(request.view.yaw, 99_999 % 360);
        assert_eq!(ready.try_iter().count(), 1);
    }

    #[test]
    fn finite_stream_requires_exact_length() {
        for n in [2, 3, 4, 8] {
            let source = b"abcdefgh";
            let mut out = Vec::new();
            assert_eq!(copy_model(&source[..n], &mut out, 3).unwrap(), n == 3);
            assert_eq!(out, &source[..n.min(3)]);
        }
        let meter = Arc::new(AtomicUsize::new(0));
        for bytes in [0, LIMIT + 1, u64::MAX] {
            assert_eq!(
                render_stl_stream(
                    std::path::Path::new("unused.exe"),
                    Meter(DEMO, meter.clone()),
                    bytes,
                    View::default(),
                )
                .unwrap_err(),
                "Размер потока STL вне допустимого диапазона"
            );
        }
        assert_eq!(meter.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn error_reply_requires_matching_version_id_and_status() {
        let reply = |kind: u32, id, status| {
            let bytes: Vec<_> = [24, kind, id, status, 0, 0, 0, 1, 0]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect();
            decode(&mut bytes.as_slice(), 0xabcdef01)
                .unwrap()
                .unwrap_err()
        };
        let kind = 0x80000001;
        let id = 0xabcdef01;
        assert_eq!(reply(kind, id, 4), "Передан неполный файл");
        assert_eq!(reply(kind, id, 8), "В файле нет доступной миниатюры");
        assert_eq!(reply(kind, id, 9), RenderError::F3dUnavailable.message());
        for (k, n, s) in [
            (kind + 1, id, 4),
            (kind, id - 1, 4),
            (kind, id, 10),
            (kind, id, u32::MAX),
        ] {
            assert_eq!(reply(k, n, s), "Несовместимый ответ рендера");
        }
    }

    impl Read for Meter {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.0.read(buf)?;
            self.1.fetch_add(n, Ordering::SeqCst);
            Ok(n)
        }
    }

    #[test]
    #[ignore = "Требуется собранный wumo-render.exe из qa/Check.ps1"]
    fn cad_without_module_refuses_before_upload() {
        let exe = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/release/wumo-render.exe")
            .canonicalize()
            .unwrap();
        let mut count = 0;
        for ext in [".step", ".stp", ".iges", ".igs", ".fbx"] {
            for name in [ext.to_owned(), ext.to_ascii_uppercase()] {
                count += 1;
                let job = Job::new().unwrap();
                let mut child = Worker::spawn(exe.as_os_str(), job.clone()).unwrap();
                let bytes = wumo_core::INPUT_LIMIT as u32;
                let mut prefix = header(37 + name.len() as u32 + bytes, OPEN_EXT, count).to_vec();
                prefix.push(name.len() as u8);
                prefix.extend(name.as_bytes());
                prefix.extend(bytes.to_le_bytes());
                child.input.write_all(&prefix).unwrap();
                // Не посылаем камеру или модель. Вход остаётся открытым, поэтому
                // ожидание EOF или попытка прочитать тело привели бы к тайм-ауту.
                assert_eq!(child.exit_for_test().unwrap(), 0);
                assert_eq!(
                    decode(&mut child.output, count).unwrap().unwrap_err(),
                    RenderError::F3dUnavailable.message()
                );
                assert_eq!(child.output.read(&mut [0]).unwrap(), 0);
                // Счётчик задания может обновиться позже сигнала процесса.
                // Ждём до Drop, который сам завершил бы дерево.
                await_processes(&job, 0);
            }
        }
        let pixels = render_stl_stream(&exe, DEMO, DEMO.len() as u64, View::default()).unwrap();
        assert_eq!(pixels.len(), PIXELS as usize);
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
        println!(
            "PASS REN-03 f3d_unavailable={count} model_bytes_sent=0 pipe_open=true active=0 next_stl=ok"
        );
    }

    #[test]
    #[ignore = "Требуется собранный wumo-render.exe из qa/Check.ps1"]
    fn early_denial_retains_the_worker_error() {
        let exe = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/release/wumo-render.exe")
            .canonicalize()
            .unwrap();
        let size = wumo_core::MESH_LIMIT + 1;
        let text = (&b"solid too large\n"[..]).chain(io::repeat(b' '));
        let refusal = render_stl_stream(&exe, text, size, View::default()).unwrap_err();
        assert_eq!(
            refusal,
            "Текстовый STL превышает 128 МиБ или миллион граней"
        );
        let mut session = Session::new(&exe, Job::small_for_test().unwrap()).unwrap();
        session.bytes = 96 << 20;
        let error = session
            .transfer(
                Some(Box::new(io::repeat(0))),
                1,
                View::default(),
                Instant::now(),
            )
            .unwrap_err();
        assert_eq!(error, "Недостаточно памяти для рендера");
        println!("PASS early rejection input=ascii-limit memory=job-limit");
    }

    #[test]
    #[ignore = "Поток почти 512 МиБ, отдельный запуск с Release wumo-render.exe"]
    fn largest_binary_stream_and_second_view() {
        let exe = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/release/wumo-render.exe")
            .canonicalize()
            .unwrap();
        let view = View::default();
        let rotated = View {
            yaw: 82,
            original: true,
            ..view
        };
        let reference = |v| render_stl_stream(&exe, DEMO, DEMO.len() as u64, v).unwrap();
        let first = reference(view);
        let next = reference(rotated);
        assert_ne!(first, next);
        // Первая и последняя части реальной модели разделены серией нулевых
        // граней. Потеря хвоста, выборка с шагом или сдвиг изменят результат.
        let count = (LIMIT - 84) / 50;
        let size = 84 + count * 50;
        let split = 84 + 50 * 12;
        let mut header = DEMO[..split].to_vec();
        header[80..84].copy_from_slice(&(count as u32).to_le_bytes());
        let input = io::Cursor::new(header)
            .chain(io::repeat(0).take(size - DEMO.len() as u64))
            .chain(&DEMO[split..]);
        let start = Instant::now();
        let mut session = Session::new(&exe, Job::new().unwrap()).unwrap();
        session.bytes = size;
        let image = session
            .transfer(Some(Box::new(input)), 1, view, start)
            .unwrap();
        let open = start.elapsed().as_millis();
        assert!(image == first);
        let redraw = Instant::now();
        let image = session.transfer(None, 2, rotated, redraw).unwrap();
        let frame = redraw.elapsed().as_millis();
        assert!(image == next);
        let peak = session.job.peak_bytes().unwrap();
        assert!((1..(768 << 20)).contains(&peak));
        println!(
            "PASS large bytes={size} count={count} open_ms={open} redraw_ms={frame} peak_job_bytes={peak} identical=2"
        );
    }

    #[test]
    #[ignore = "Требуется собранный wumo-render.exe из qa/Check.ps1"]
    fn stream_length_mismatch_discards_frame() {
        let exe = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/release/wumo-render.exe")
            .canonicalize()
            .unwrap();
        let size = DEMO.len() as u64;
        // В обоих случаях первые size байт образуют полный, пригодный STL.
        // Даже валидный кадр не должен достаться клиенту при неверной длине.
        for (declared, extra) in [(size + 1, &b""[..]), (size, &b"extra"[..])] {
            let result = render_stl_stream(&exe, DEMO.chain(extra), declared, View::default());
            assert_eq!(
                result.unwrap_err(),
                "Во время чтения изменился размер файла"
            );
            println!(
                "PASS stream expected={declared} actual={} frame=false",
                DEMO.len() + extra.len()
            );
        }
        let rgba = render_stl_stream(&exe, DEMO, size, View::default()).unwrap();
        assert_eq!(rgba.len(), PIXELS as usize);
        println!("PASS stream expected={size} actual={size} frame=true");
    }

    #[test]
    #[ignore = "Требуется собранный wumo-render.exe из qa/Check.ps1"]
    fn denied_job_never_reads_the_model() {
        let exe = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/release/wumo-render.exe")
            .canonicalize()
            .unwrap();
        for allow in [true, false] {
            let meter = Arc::new(AtomicUsize::new(0));
            let (tx, rx) = mpsc::channel();
            let worker = exe.clone();
            let mut preview = Preview::with_worker_factory(
                move |f| tx.send(f).unwrap(),
                move || {
                    Ok((
                        worker.clone(),
                        if allow {
                            Job::new()?
                        } else {
                            Job::without_assignment()?
                        },
                    ))
                },
            );
            preview.open(Source::Metered(meter.clone()), View::default());
            let result = rx.recv_timeout(Duration::from_secs(8)).unwrap().rgba;
            let count = meter.load(Ordering::SeqCst);
            println!("Job allow={allow}, bytes={count}");
            if allow {
                assert!(result.is_ok());
                assert_eq!(count, DEMO.len());
            } else {
                assert_eq!(
                    result.unwrap_err(),
                    "Не удалось запустить изолированный рендер"
                );
                assert_eq!(count, 0);
            }
        }
    }

    fn await_stalled_tree(job: &Job) {
        let limit = Instant::now() + Duration::from_secs(2);
        loop {
            let images = job.test_images();
            if let Ok(names) = &images
                && names.iter().filter(|s| *s == "stalled_render.exe").count() == 2
            {
                println!("PASS stalled images={names:?}");
                return;
            }
            assert!(
                Instant::now() < limit,
                "Ожидались два stalled_render.exe, получено {images:?}"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn await_processes(job: &Job, count: u32) {
        let limit = std::time::Instant::now() + Duration::from_secs(2);
        while job.active_count().unwrap() != count {
            assert!(
                std::time::Instant::now() < limit,
                "Ожидалось процессов в Job: {count}"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    #[ignore = "Требуется Release wumo-render.exe из qa/Check.ps1"]
    fn constrained_render_and_slow_input() {
        let exe = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/release/wumo-render.exe")
            .canonicalize()
            .unwrap();
        let small = Job::small_for_test().unwrap();
        let mut worker = Worker::spawn(exe.as_os_str(), small.clone()).unwrap();
        // Рендер должен отклонить резервирование 96 МиБ ещё до чтения тела.
        // Тело не выделяем и не передаём. Контрольный поток ограничивает ожидание.
        let (tx, rx) = mpsc::channel::<()>();
        let guard = small.clone();
        let watchdog = thread::spawn(move || {
            if rx.recv_timeout(Duration::from_secs(5)).is_err() {
                guard.terminate();
            }
        });
        let n = 96u32 << 20;
        for value in [
            40 + n,
            0x00010001,
            7,
            u32::from_le_bytes(*b".stl"),
            n,
            35000,
            25000,
            1000,
            650,
            120,
            512,
            0x75f2bf,
            0,
        ] {
            worker.input.write_all(&value.to_le_bytes()).unwrap();
        }
        let result = decode(&mut worker.output, 7).unwrap();
        tx.send(()).unwrap();
        watchdog.join().unwrap();
        assert_eq!(result.unwrap_err(), "Недостаточно памяти для рендера");
        drop(worker);
        await_processes(&small, 0);
        println!("PASS memory process_limit_mib=64 requested_mib=96 status=limit active=0");

        struct Blocked(mpsc::Sender<()>, mpsc::Receiver<()>);
        impl Read for Blocked {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                self.0.send(()).unwrap();
                self.1.recv_timeout(Duration::from_secs(9)).unwrap();
                Ok(0)
            }
        }
        // Отдельно блокируем сам источник, который не принадлежит заданию.
        let job = Job::new().unwrap();
        let mut session = Session::new(&exe, job.clone()).unwrap();
        session.bytes = DEMO.len() as u64;
        let (start, entered) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let thread = thread::spawn(move || {
            session.transfer(
                Some(Box::new(Blocked(start, wait))),
                1,
                View::default(),
                Instant::now(),
            )
        });
        entered.recv_timeout(Duration::from_secs(2)).unwrap();
        // Windows может добавить в задание служебный процесс консоли.
        // До тайм-аута должен работать ровно один рендер, после него — ни одного процесса.
        let images = job.test_images().unwrap();
        println!("blocked_read images={images:?}");
        assert_eq!(images.iter().filter(|s| *s == "wumo-render.exe").count(), 1);
        assert!(
            images
                .iter()
                .all(|s| matches!(s.as_str(), "conhost.exe" | "wumo-render.exe"))
        );
        thread::sleep(Duration::from_secs(5));
        await_processes(&job, 0);
        assert!(!thread.is_finished());
        release.send(()).unwrap();
        assert_eq!(thread.join().unwrap().unwrap_err(), "Время рендера истекло");
        let rgba = render_stl_stream(&exe, DEMO, DEMO.len() as u64, View::default()).unwrap();
        assert_eq!(rgba.len(), PIXELS as usize);
        println!("PASS blocked_read active=0 reader_waited_for_release=true recovered=true");
    }

    #[test]
    #[ignore = "Нужны собранные процессы из qa/Check.ps1"]
    fn invalid_worker_frame_recovers() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/release")
            .canonicalize()
            .unwrap();
        let view = View::default();
        let reference =
            render_stl_stream(&dir.join("wumo-render.exe"), DEMO, DEMO.len() as u64, view).unwrap();
        for case in 1..=10 {
            let (tx, rx) = mpsc::channel();
            let first = Job::new().unwrap();
            let mut broken = Some(first.clone());
            let dir = dir.clone();
            let mut preview = Preview::with_worker_factory(
                move |frame| {
                    let _ = tx.send(frame);
                },
                move || match broken.take() {
                    Some(job) => Ok((dir.join("examples/invalid_render.exe"), job)),
                    None => Ok((dir.join("wumo-render.exe"), Job::new()?)),
                },
            );
            let sent = preview.open(
                Source::Sample,
                View {
                    color: case,
                    ..view
                },
            );
            let error = rx.recv_timeout(Duration::from_secs(8)).unwrap();
            assert_eq!(error.id, sent);
            assert_eq!(
                error.rgba.unwrap_err(),
                match case {
                    1 | 2 => "Несовместимый ответ рендера",
                    3 | 4 => "Неверный размер кадра",
                    5 | 8 => "Процесс рендера прервал передачу",
                    10 => "Некорректная прозрачность кадра",
                    _ => "Нарушена граница кадра рендера",
                }
            );
            await_processes(&first, 0);
            let id = preview.redraw(view);
            let restored = rx.recv_timeout(Duration::from_secs(8)).unwrap();
            assert_eq!(restored.id, id);
            assert!(restored.rgba.unwrap() == reference);
            assert!(rx.try_recv().is_err());
            println!("PASS ipc case={case} published=false active=0 retry=identical");
        }
    }

    #[test]
    #[ignore = "Нужен release-рендер и каталог target/tmp из qa/Check.ps1"]
    fn idle_releases_worker_and_reopens_changed_path() {
        use std::{io::Seek, time::SystemTime};
        let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .canonicalize()
            .unwrap();
        let worker = target.join("release/wumo-render.exe");
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = target
            .join("tmp")
            .join(format!("простой-{}-{nonce}.ObJ", std::process::id()));
        let mut file = File::create_new(&path).unwrap();
        let write_model = |file: &mut File, height| {
            file.rewind().unwrap();
            write!(file, "v 0 0 0\nv 2 0 0\nv 0 {height} 0\nf 1 2 3\n").unwrap();
            file.sync_all().unwrap();
        };
        write_model(&mut file, 2);
        let (tx, rx) = mpsc::channel();
        let (jobs, created) = mpsc::channel();
        let mut preview = Preview::with_worker_factory(
            move |f| {
                let _ = tx.send(f);
            },
            move || {
                let job = Job::new()?;
                jobs.send(job.clone()).unwrap();
                Ok((worker.clone(), job))
            },
        );
        let recv = |id| {
            let frame = rx.recv_timeout(Duration::from_secs(8)).unwrap();
            assert_eq!(frame.id, id);
            frame.rgba.unwrap()
        };
        let view = View::default();
        let original = recv(preview.open(Source::Path(path.clone()), view));
        let first = created.try_recv().unwrap();
        write_model(&mut file, 5);
        drop(file);
        // Одна модель на сеанс. Поворот и возврат не читают новый файл.
        assert!(recv(preview.redraw(View { yaw: 80, ..view })) != original);
        let start = Instant::now();
        assert!(recv(preview.redraw(view)) == original);
        assert!(created.try_recv().is_err());
        let images = first.test_images().unwrap();
        println!("PASS idle images={images:?}");
        assert_eq!(images.iter().filter(|s| *s == "wumo-render.exe").count(), 1);
        while first.active_count().unwrap() != 0 {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "Сеанс не освобождён"
            );
            thread::sleep(Duration::from_millis(25));
        }
        let elapsed = start.elapsed().as_millis();
        assert!(elapsed >= 15000);
        assert!(created.try_recv().is_err());
        let reloaded = recv(preview.redraw(view));
        let second = created.try_recv().unwrap();
        assert!(reloaded != original);
        let explicit = recv(preview.open(Source::Path(path), view));
        assert!(explicit == reloaded);
        await_processes(&second, 0);
        let third = created.try_recv().unwrap();
        drop(preview);
        await_processes(&third, 0);
        println!(
            "PASS idle elapsed_ms={elapsed} first_active=0 reused_before_idle=true changed_after_idle=true explicit_match=true"
        );
    }

    #[test]
    #[ignore = "Нужны оба EXE из qa/Check.ps1"]
    fn pause_stops_tree_and_defers_only_latest_frame() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/release")
            .canonicalize()
            .unwrap();
        let (tx, rx) = mpsc::channel();
        let first = Job::new().unwrap();
        let second = Job::new().unwrap();
        let mut jobs = [
            (dir.join("examples/stalled_render.exe"), first.clone()),
            (dir.join("wumo-render.exe"), second.clone()),
        ]
        .into_iter();
        let created = Arc::new(AtomicUsize::new(0));
        let count = created.clone();
        let mut preview = Preview::with_worker_factory(
            move |f| {
                let _ = tx.send(f);
            },
            move || {
                count.fetch_add(1, Ordering::SeqCst);
                Ok(jobs.next().expect("Лишний процесс"))
            },
        );
        let view = View::default();
        preview.open(Source::Sample, view);
        await_stalled_tree(&first);
        preview.pause();
        await_processes(&first, 0);
        let obsolete = Arc::new(AtomicUsize::new(0));
        let latest = Arc::new(AtomicUsize::new(0));
        preview.open(Source::Metered(obsolete.clone()), view);
        preview.open(Source::Metered(latest.clone()), view);
        for yaw in 0..180 {
            preview.redraw(View { yaw, ..view });
        }
        let id = preview.redraw(view);
        preview.pause();
        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err());
        assert_eq!(created.load(Ordering::SeqCst), 1);
        assert_eq!(latest.load(Ordering::SeqCst), 0);
        preview.resume();
        preview.resume();
        let frame = rx.recv_timeout(Duration::from_secs(6)).unwrap();
        assert_eq!(frame.id, id);
        assert_eq!(frame.rgba.unwrap().len(), PIXELS as usize);
        assert_eq!(obsolete.load(Ordering::SeqCst), 0);
        assert_eq!(latest.load(Ordering::SeqCst), DEMO.len());
        preview.pause();
        await_processes(&second, 0);
        preview.resume();
        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err());
        assert_eq!(created.load(Ordering::SeqCst), 2);
        println!(
            "PASS pause test_workers=2->0 job_active=0 reads_during_pause=0 latest_id={id} bytes={} idle_restart=false",
            DEMO.len()
        );
    }

    #[test]
    #[ignore = "Нужны оба EXE из qa/Check.ps1"]
    fn stalled_tree_recovers() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/release")
            .canonicalize()
            .unwrap();
        for cancel in [false, true] {
            let dir = dir.clone();
            let (tx, rx) = mpsc::channel();
            let first = Job::new().unwrap();
            let mut stalled = Some(first.clone());
            let mut preview = Preview::with_worker_factory(
                move |f| {
                    let _ = tx.send(f);
                },
                move || match stalled.take() {
                    Some(job) => Ok((dir.join("examples/stalled_render.exe"), job)),
                    None => Ok((dir.join("wumo-render.exe"), Job::new()?)),
                },
            );
            let start = std::time::Instant::now();
            let old = preview.open(Source::Sample, View::default());
            await_stalled_tree(&first);
            assert!(rx.try_recv().is_err());
            if !cancel {
                let error = rx.recv_timeout(Duration::from_secs(8)).unwrap();
                assert_eq!(error.id, old);
                assert_eq!(error.rgba.unwrap_err(), "Время рендера истекло");
                assert!(start.elapsed() >= Duration::from_secs(5));
            }
            let next = preview.open(Source::Sample, View::default());
            await_processes(&first, 0);
            let elapsed = start.elapsed().as_millis();
            let frame = rx.recv_timeout(Duration::from_secs(6)).unwrap();
            assert_eq!(frame.id, next);
            let data = frame.rgba.unwrap();
            assert_eq!(data.len(), PIXELS as usize);
            assert!(data.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
            println!(
                "PASS tree cancel={cancel} test_workers=2->0 job_active=0 elapsed_ms={elapsed} recovered={next}"
            );
        }
    }

    #[test]
    fn rejects_bad_frame_headers_before_allocating() {
        let good = [
            24 + PIXELS,
            0x80000001,
            1,
            0,
            SIDE,
            SIDE,
            SIDE * 4,
            1,
            PIXELS,
        ];
        for i in 0..9 {
            let mut words = good;
            words[i] = u32::MAX;
            let data: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
            assert!(decode(&mut data.as_slice(), 1).unwrap().is_err());
        }
        let data: Vec<_> = good.into_iter().flat_map(u32::to_le_bytes).collect();
        assert!(decode(&mut data.as_slice(), 1).is_err());
    }
}
