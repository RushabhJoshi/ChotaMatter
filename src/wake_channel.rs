use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
#[cfg(test)]
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Waker};
#[cfg(test)]
use std::time::{Duration, Instant};

struct ChannelState<T> {
    queue: VecDeque<T>,
    waker: Option<Waker>,
    sender_count: usize,
    receiver_dropped: bool,
}

struct Shared<T> {
    state: Mutex<ChannelState<T>>,
    cvar: Condvar,
}

pub struct Sender<T> {
    shared: Arc<Shared<T>>,
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        if let Ok(mut state) = self.shared.state.lock() {
            state.sender_count += 1;
        }
        Self {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        let waker = {
            let Ok(mut state) = self.shared.state.lock() else {
                return;
            };
            state.sender_count = state.sender_count.saturating_sub(1);
            if state.sender_count == 0 {
                state.waker.take()
            } else {
                None
            }
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        self.shared.cvar.notify_all();
    }
}

impl<T> Sender<T> {
    pub fn send(&self, value: T) -> Result<(), T> {
        let waker = {
            let Ok(mut state) = self.shared.state.lock() else {
                return Err(value);
            };
            if state.receiver_dropped {
                return Err(value);
            }
            state.queue.push_back(value);
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        self.shared.cvar.notify_one();
        Ok(())
    }
}

pub struct Receiver<T> {
    shared: Arc<Shared<T>>,
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.receiver_dropped = true;
            state.waker = None;
        }
    }
}

impl<T> Receiver<T> {
    /// Awaits until at least one item is available (returning all currently queued items),
    /// or returns `None` once all senders are dropped and the queue is empty.
    pub fn recv_batch(&self) -> RecvBatchFuture<'_, T> {
        RecvBatchFuture {
            shared: &self.shared,
        }
    }

    /// Blocking receive with timeout, primarily for synchronous tests.
    #[cfg(test)]
    pub fn recv_timeout(&self, timeout: Duration) -> Result<T, RecvTimeoutError> {
        let deadline = Instant::now() + timeout;
        let Ok(mut state) = self.shared.state.lock() else {
            return Err(RecvTimeoutError::Disconnected);
        };
        loop {
            if let Some(item) = state.queue.pop_front() {
                return Ok(item);
            }
            if state.sender_count == 0 {
                return Err(RecvTimeoutError::Disconnected);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(RecvTimeoutError::Timeout);
            }
            let remaining = deadline.saturating_duration_since(now);
            let Ok((guard, wait_res)) = self.shared.cvar.wait_timeout(state, remaining) else {
                return Err(RecvTimeoutError::Disconnected);
            };
            state = guard;
            if wait_res.timed_out() && state.queue.is_empty() && state.sender_count > 0 {
                return Err(RecvTimeoutError::Timeout);
            }
        }
    }
}

pub struct RecvBatchFuture<'a, T> {
    shared: &'a Arc<Shared<T>>,
}

impl<T> Future for RecvBatchFuture<'_, T> {
    type Output = Option<Vec<T>>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let Ok(mut state) = self.shared.state.lock() else {
            return Poll::Ready(None);
        };
        if !state.queue.is_empty() {
            let batch = state.queue.drain(..).collect();
            return Poll::Ready(Some(batch));
        }
        if state.sender_count == 0 {
            return Poll::Ready(None);
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

pub fn channel<T>() -> (Sender<T>, Receiver<T>) {
    let shared = Arc::new(Shared {
        state: Mutex::new(ChannelState {
            queue: VecDeque::new(),
            waker: None,
            sender_count: 1,
            receiver_dropped: false,
        }),
        cvar: Condvar::new(),
    });
    (
        Sender {
            shared: Arc::clone(&shared),
        },
        Receiver { shared },
    )
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::RecvTimeoutError;
    use std::task::{Context, Poll, Wake, Waker};
    use std::time::Duration;

    use super::channel;

    struct CounterWaker(Arc<AtomicUsize>);

    impl Wake for CounterWaker {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn wake_channel_batches_items_and_closes_when_senders_drop() {
        let (tx, rx) = channel::<i32>();
        let wake_count = Arc::new(AtomicUsize::new(0));
        let waker = Waker::from(Arc::new(CounterWaker(Arc::clone(&wake_count))));
        let mut cx = Context::from_waker(&waker);

        let mut fut = rx.recv_batch();
        assert!(Pin::new(&mut fut).poll(&mut cx).is_pending());

        tx.send(10).unwrap();
        tx.send(20).unwrap();
        assert_eq!(wake_count.load(Ordering::SeqCst), 1);

        match Pin::new(&mut fut).poll(&mut cx) {
            Poll::Ready(Some(batch)) => assert_eq!(batch, vec![10, 20]),
            other => panic!("expected batch, got {other:?}"),
        }

        let mut fut2 = rx.recv_batch();
        assert!(Pin::new(&mut fut2).poll(&mut cx).is_pending());
        drop(tx);
        assert_eq!(wake_count.load(Ordering::SeqCst), 2);

        match Pin::new(&mut fut2).poll(&mut cx) {
            Poll::Ready(None) => {}
            other => panic!("expected None after sender drop, got {other:?}"),
        }
    }

    #[test]
    fn wake_channel_recv_timeout_returns_items_timeout_and_disconnected() {
        let (tx, rx) = channel::<&'static str>();
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(15)),
            Err(RecvTimeoutError::Timeout)
        );
        tx.send("hello").unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_millis(50)), Ok("hello"));
        drop(tx);
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(50)),
            Err(RecvTimeoutError::Disconnected)
        );
    }
}
