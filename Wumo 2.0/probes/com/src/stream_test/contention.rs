//! Две независимые фабрики в одном клиенте. Первая держит рендер в Read,
//! вторая сначала получает тайм-аут, затем дожидается своей очереди.
use super::*;
use std::thread;
use windows::Win32::UI::Shell::IThumbnailProvider;

fn monitored(factory: &IClassFactory, gate: Arc<Gate>, fault: Fault) -> Result<IThumbnailProvider> {
    let provider = object(factory)?;
    let init: IInitializeWithStream = provider.cast()?;
    // SAFETY: синтетические данные живут весь тест, поток и его обёртка
    // создаются в том же MTA, в котором вызывается поставщик.
    unsafe {
        let stream: IStream = Source {
            stream: SHCreateMemStream(Some(DEMO)).ok_or(E_FAIL)?,
            fault,
            gate,
        }
        .into();
        init.Initialize(&stream, 0)?;
    }
    Ok(provider)
}

impl Gate {
    fn untouched(&self) -> bool {
        !self.stat.load(SeqCst) && !self.seek.load(SeqCst) && !self.read.load(SeqCst)
    }
}

fn assert_demo(bitmap: &crate::Bitmap) {
    let hash = pixels(bitmap, SIDE)
        .iter()
        .fold(0xcbf29ce484222325u64, |v, b| {
            (v ^ *b as u64).wrapping_mul(0x100000001b3)
        });
    assert_eq!(hash, 0xe9f42ca3a28ad5f7);
}

pub fn check_lengths(factory: &IClassFactory) -> Result<()> {
    for fault in [Fault::EarlyEnd, Fault::ExtraByte, Fault::InvalidCount] {
        let gate = Arc::new(Gate::default());
        let provider = monitored(factory, gate.clone(), fault)?;
        let code = thumbnail(&provider, SIDE).err().unwrap().code();
        assert_eq!(code, STG_E_READFAULT, "{fault:?}");
        assert!(gate.entered.load(SeqCst) && gate.read.load(SeqCst));
        assert_demo(&thumbnail(&provider, SIDE)?);
        println!("PASS length {fault:?} read_fault=true bitmap=false retry=identical");
    }
    Ok(())
}

/// Срок каждого Read истекает на стороне поставщика. Сам поток
/// остаётся в IStream, занимая место вплоть до сигнала от стенда.
pub fn blocked_readers(factory: &IClassFactory) -> Result<impl FnOnce() + use<>> {
    let mut gates = Vec::new();
    for _ in 0..4 {
        let gate = Arc::new(Gate::default());
        let provider = monitored(factory, gate.clone(), Fault::Read)?;
        let code = thumbnail(&provider, SIDE).err().unwrap().code();
        assert_eq!(code, ERROR_TIMEOUT.to_hresult());
        assert!(gate.entered.load(SeqCst));
        gates.push(gate);
    }
    let observer = Arc::new(Gate::default());
    let waiting = monitored(factory, observer.clone(), Fault::Healthy)?;
    let code = thumbnail(&waiting, SIDE).err().unwrap().code();
    assert_eq!(code, ERROR_BUSY.to_hresult());
    assert!(observer.untouched());
    gates.pop().unwrap().release.store(true, SeqCst);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match thumbnail(&waiting, SIDE) {
            Ok(bitmap) => {
                assert_demo(&bitmap);
                break;
            }
            Err(e) if e.code() == ERROR_BUSY.to_hresult() && Instant::now() < deadline => {
                assert!(observer.untouched());
                thread::sleep(Duration::from_millis(5));
            }
            Err(e) => return Err(e),
        }
    }
    println!("PASS DLL readers=4 fifth=busy untouched=true released=1 retry=identical");
    Ok(move || {
        for gate in gates {
            gate.release.store(true, SeqCst);
        }
    })
}

pub fn check(
    factory: &IClassFactory,
    create: impl FnOnce() -> Result<IClassFactory> + Send,
) -> Result<()> {
    let blocker = Arc::new(Gate::default());
    let observer = Arc::new(Gate::default());
    let provider = monitored(factory, observer.clone(), Fault::Healthy)?;
    thread::scope(|scope| {
        let task = blocker.clone();
        let held = scope.spawn(move || -> Result<HRESULT> {
            // SAFETY: отдельный MTA. Интерфейсы создаём локально и освобождаем
            // до парного CoUninitialize при выходе из области видимости.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
            let _apartment = crate::Apartment;
            let factory = create()?;
            let first = monitored(&factory, task, Fault::LongReadError)?;
            Ok(thumbnail(&first, SIDE).err().unwrap().code())
        });
        let until = Instant::now() + Duration::from_secs(4);
        while !blocker.entered.load(SeqCst) {
            assert!(
                Instant::now() < until && !held.is_finished(),
                "Первый запрос не дошёл до Read"
            );
            thread::sleep(Duration::from_millis(5));
        }
        let start = Instant::now();
        let code = thumbnail(&provider, SIDE).err().unwrap().code();
        let timeout = start.elapsed().as_millis();
        assert_eq!(code, ERROR_TIMEOUT.to_hresult());
        assert!(
            (6000..7500).contains(&timeout),
            "Тайм-аут очереди {timeout} мс"
        );
        assert!(observer.untouched() && !held.is_finished());

        // Тот же источник повторяет запрос. Ожидание больше 5 с, но меньше
        // срока очереди. У маленькой модели затем есть собственные 5 с.
        let release = scope.spawn(|| {
            thread::sleep(Duration::from_millis(5200));
            let clean = observer.untouched();
            blocker.release.store(true, SeqCst);
            clean
        });
        let again = Instant::now();
        let bitmap = thumbnail(&provider, SIDE)?;
        let retry = again.elapsed().as_millis();
        assert!(release.join().unwrap());
        assert_eq!(held.join().unwrap()?, STG_E_READFAULT);
        assert!(retry >= 5000 && observer.read.load(SeqCst));
        assert_demo(&bitmap);
        println!(
            "PASS queue timeout_ms={timeout} stat=0 seek=0 read=0 bitmap=false retry_ms={retry} next=identical"
        );
        Ok(())
    })
}
