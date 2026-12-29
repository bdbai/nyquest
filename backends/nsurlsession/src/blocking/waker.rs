use std::sync::Mutex;
use std::thread::Thread;

pub(crate) struct BlockingWaker {
    thread: Mutex<Thread>,
}

impl BlockingWaker {
    pub(crate) fn new_from_current_thread() -> Self {
        let thread = std::thread::current();
        BlockingWaker {
            thread: Mutex::new(thread),
        }
    }

    pub(crate) fn wake(&self) {
        self.thread.lock().unwrap().unpark();
    }

    pub(super) fn register_current_thread(&self) {
        *self.thread.lock().unwrap() = std::thread::current();
    }
}

#[test]
fn registers_original_thread_after_reader_moves() {
    let waker = BlockingWaker::new_from_current_thread();
    std::thread::scope(|scope| {
        scope.spawn(|| waker.register_current_thread());
    });
    waker.register_current_thread();
    assert_eq!(
        waker.thread.lock().unwrap().id(),
        std::thread::current().id()
    );
}
