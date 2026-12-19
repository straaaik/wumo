//! Один активный запрос на экземпляр клиента. Ожидание ограничено отдельно
//! от срока рендера. Мьютекс не удерживается при обращениях к COM и рендеру.
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};
use windows::Win32::Foundation::{E_OUTOFMEMORY, E_UNEXPECTED, ERROR_TIMEOUT};
use windows_core::Result;

const WAIT: Duration = Duration::from_secs(6);
static QUEUE: Queue = Queue::new();

pub(super) fn acquire() -> Result<Turn<'static>> {
    QUEUE.enter(Instant::now() + WAIT)
}

struct State {
    active: bool,
    waiting: VecDeque<Arc<Condvar>>,
}

struct Queue(Mutex<State>);

#[must_use]
pub(super) struct Turn<'a>(&'a Queue);

impl Queue {
    const fn new() -> Self {
        Self(Mutex::new(State {
            active: false,
            waiting: VecDeque::new(),
        }))
    }

    fn enter(&self, deadline: Instant) -> Result<Turn<'_>> {
        let mut state = self.0.lock().map_err(|_| E_UNEXPECTED)?;
        if Instant::now() >= deadline {
            return Err(ERROR_TIMEOUT.to_hresult().into());
        }
        if !state.active && state.waiting.is_empty() {
            state.active = true;
            return Ok(Turn(self));
        }
        state.waiting.try_reserve(1).map_err(|_| E_OUTOFMEMORY)?;
        let waiter = Arc::new(Condvar::new());
        state.waiting.push_back(waiter.clone());
        loop {
            let now = Instant::now();
            let first = state
                .waiting
                .front()
                .is_some_and(|p| Arc::ptr_eq(p, &waiter));
            if now >= deadline || (first && !state.active) {
                if first {
                    state.waiting.pop_front();
                } else {
                    state.waiting.retain(|p| !Arc::ptr_eq(p, &waiter));
                }
                if state.waiting.is_empty() {
                    // Статическая очередь DLL не получит Drop при FreeLibrary.
                    state.waiting = VecDeque::new();
                }
                if now >= deadline {
                    state.notify_head();
                    return Err(ERROR_TIMEOUT.to_hresult().into());
                }
                state.active = true;
                return Ok(Turn(self));
            }
            // Ложное пробуждение не продлевает срок ожидания.
            state = waiter
                .wait_timeout(state, deadline - now)
                .map_err(|_| E_UNEXPECTED)?
                .0;
        }
    }
}

impl State {
    fn notify_head(&self) {
        if !self.active
            && let Some(next) = self.waiting.front()
        {
            next.notify_one();
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut state = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        state.active = false;
        state.notify_head();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, thread};

    fn until() -> Instant {
        Instant::now() + Duration::from_secs(3)
    }

    fn waiting(queue: &Queue, n: usize) {
        let deadline = until();
        while queue.0.lock().unwrap().waiting.len() != n {
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
    }

    #[test]
    fn fifo_survives_expired_waiter_and_releases_storage() {
        let queue = Queue::new();
        let held = queue.enter(until()).unwrap();
        let (tx, rx) = mpsc::channel();
        thread::scope(|s| {
            for id in 1..=3 {
                let queue = &queue;
                let tx = tx.clone();
                s.spawn(move || {
                    let _turn = queue.enter(until()).unwrap();
                    tx.send(id).unwrap();
                });
                waiting(queue, id);
            }
            let err = queue
                .enter(Instant::now() + Duration::from_millis(30))
                .err()
                .unwrap();
            assert_eq!(err.code(), ERROR_TIMEOUT.to_hresult());
            assert!(rx.try_recv().is_err());
            drop(held);
        });
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(queue.0.lock().unwrap().waiting.capacity(), 0);
        drop(queue.enter(until()).unwrap());
    }

    #[test]
    fn expiry_precedes_handoff_and_wait_does_not_restart() {
        let queue = Queue::new();
        assert_eq!(
            queue.enter(Instant::now()).err().unwrap().code(),
            ERROR_TIMEOUT.to_hresult()
        );
        let held = queue.enter(until()).unwrap();
        thread::scope(|scope| {
            let pending = scope.spawn(|| {
                queue
                    .enter(Instant::now() + Duration::from_millis(150))
                    .err()
                    .unwrap()
                    .code()
            });
            waiting(&queue, 1);
            let next = scope.spawn(|| queue.enter(until()).is_ok());
            waiting(&queue, 2);
            for _ in 0..3 {
                queue
                    .0
                    .lock()
                    .unwrap()
                    .waiting
                    .front()
                    .unwrap()
                    .notify_one();
            }
            assert_eq!(pending.join().unwrap(), ERROR_TIMEOUT.to_hresult());
            waiting(&queue, 1);
            drop(held);
            assert!(next.join().unwrap());
        });
    }

    #[test]
    fn unwinding_releases_the_next_turn() {
        let queue = Queue::new();
        assert!(
            std::panic::catch_unwind(|| {
                let _turn = queue.enter(until()).unwrap();
                panic!("имитация отказа поставщика");
            })
            .is_err()
        );
        drop(queue.enter(until()).unwrap());
    }
}
