use std::future::Future;

use crate::error::Error;

/// `reqwest` panics outside a tokio runtime, so this crate owns one and callers can
/// use any executor.
#[cfg(feature = "bundled-runtime")]
mod bundled {
    use std::io;
    use std::sync::LazyLock;

    use tokio::runtime::{Builder, Runtime};

    use crate::error::Error;

    /// `LazyLock` builds exactly one runtime. A second one that lost a race would be
    /// dropped, and dropping a runtime inside async code panics.
    static RUNTIME: LazyLock<io::Result<Runtime>> = LazyLock::new(|| {
        Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("ya-music-net")
            .enable_all()
            .build()
    });

    pub(super) fn runtime() -> Result<&'static Runtime, Error> {
        // `io::Error` is not `Clone`, so each caller gets a copy of the message.
        RUNTIME
            .as_ref()
            .map_err(|error| Error::Runtime(io::Error::new(error.kind(), error.to_string())))
    }
}

/// Run a future on this crate's tokio runtime. The result can be awaited on any
/// executor. The future runs to its end even when the caller stops waiting.
///
/// Without the `bundled-runtime` feature, the future runs in place and the caller has
/// to be inside a tokio runtime.
#[cfg(feature = "bundled-runtime")]
pub async fn run_on_runtime<F, T>(future: F) -> Result<T, Error>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    bundled::runtime()?
        .spawn(future)
        .await
        .map_err(|error| Error::Runtime(error.into()))
}

/// Run a future in place, on the caller's tokio runtime.
#[cfg(not(feature = "bundled-runtime"))]
pub async fn run_on_runtime<F, T>(future: F) -> Result<T, Error>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    Ok(future.await)
}

/// Start a future on this crate's tokio runtime and do not wait for it.
#[cfg(all(feature = "ynison", feature = "bundled-runtime"))]
pub(crate) fn spawn(future: impl Future<Output = ()> + Send + 'static) -> Result<(), Error> {
    bundled::runtime()?.spawn(future);

    Ok(())
}

/// Start a future on the caller's tokio runtime and do not wait for it.
#[cfg(all(feature = "ynison", not(feature = "bundled-runtime")))]
pub(crate) fn spawn(future: impl Future<Output = ()> + Send + 'static) -> Result<(), Error> {
    tokio::runtime::Handle::try_current()
        .map_err(|error| Error::Runtime(std::io::Error::other(error)))?
        .spawn(future);

    Ok(())
}

#[cfg(all(test, feature = "bundled-runtime"))]
mod tests {
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;

    #[test]
    fn a_task_completes_when_awaited_off_the_runtime() {
        let value = block_on(run_on_runtime(async { 6 * 7 }));

        assert_eq!(value.expect("the task completed"), 42);
    }

    #[test]
    fn a_panicking_task_is_an_error() {
        let result = block_on(run_on_runtime(async { panic!("expected by this test") }));

        assert!(matches!(result, Err::<(), _>(Error::Runtime(_))));
    }

    /// A minimal executor with no tokio reactor.
    fn block_on<F: Future>(future: F) -> F::Output {
        let mut future = pin!(future);
        let mut context = Context::from_waker(Waker::noop());

        loop {
            if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
                return value;
            }
            std::thread::yield_now();
        }
    }
}
