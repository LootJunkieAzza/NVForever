//! [design] One-shot loading work. Dropping the receiver abandons the result without
//! joining the worker, so closing a window never waits for an outstanding read.

use std::sync::{mpsc, Mutex};

pub struct LoadTask<T>(Mutex<mpsc::Receiver<T>>);

impl<T: Send + 'static> LoadTask<T> {
    pub fn spawn(name: &str, work: impl FnOnce() -> T + Send + 'static) -> Result<Self, String> {
        let (send, receive) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let _ = send.send(work());
            })
            .map_err(|error| format!("could not start {name}: {error}"))?;
        Ok(Self(Mutex::new(receive)))
    }

    pub fn poll(&mut self) -> Result<Option<T>, String> {
        match self.0.get_mut().expect("exclusive loading receiver").try_recv() {
            Ok(result) => Ok(Some(result)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Err("loading worker stopped before returning its result".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    const TIMEOUT: Duration = Duration::from_secs(5);

    fn complete<T: Send + 'static>(task: &mut LoadTask<T>) -> Result<T, String> {
        let until = Instant::now() + TIMEOUT;
        loop {
            if let Some(result) = task.poll()? {
                return Ok(result);
            }
            assert!(Instant::now() < until, "worker did not complete");
            std::thread::yield_now();
        }
    }

    #[test]
    fn pending_reads_never_block_poll_and_the_order_is_preserved() {
        let (release, wait) = mpsc::channel();
        let order = [2_u32, 1, 5, 3];
        let prepare = move || order.into_iter().map(|id| id.to_le_bytes()).collect::<Vec<_>>();
        let mut task = LoadTask::spawn("ordered loader", move || {
            wait.recv_timeout(TIMEOUT).unwrap();
            prepare()
        }).unwrap();

        for _ in 0..128 {
            assert_eq!(task.poll().unwrap(), None);
        }
        release.send(()).unwrap();
        assert_eq!(complete(&mut task).unwrap(), prepare());
    }

    #[test]
    fn save_errors_and_worker_disconnect_are_distinct() {
        let mut refused = LoadTask::spawn("refused loader", || Err::<(), _>("invalid save")).unwrap();
        assert_eq!(complete(&mut refused).unwrap(), Err("invalid save"));
        let mut panic = LoadTask::spawn("failed loader", || panic!("worker test")).unwrap();
        assert!(complete::<()>(&mut panic).unwrap_err().contains("loading worker stopped"));
    }

    #[test]
    fn closing_abandons_in_flight_work_without_waiting_for_it() {
        let (release, wait) = mpsc::channel();
        let (freed, dropped) = mpsc::channel();
        struct ResultGuard(mpsc::Sender<()>);
        impl Drop for ResultGuard {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }

        let task = LoadTask::spawn("cancelled loader", move || {
            wait.recv_timeout(TIMEOUT).unwrap();
            ResultGuard(freed)
        }).unwrap();
        drop(task);
        release.send(()).unwrap();
        dropped.recv_timeout(TIMEOUT).unwrap();
    }
}
