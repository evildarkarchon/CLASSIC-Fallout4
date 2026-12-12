//! Shared-runtime timer helpers replacing `iced::time` (omitted because `iced/tokio` is disabled).
//!
//! All periodic subscriptions and delayed one-shot tasks execute on CLASSIC's single shared
//! Tokio runtime through `SharedTokioExecutor`.

use std::hash::Hash;
use std::time::Duration;

use iced::{Subscription, Task};

/// Creates a periodic [`Subscription`] ticking every `period` on `SharedTokioExecutor`.
///
/// The first immediate tick of `tokio::time::interval` is consumed so the first emitted `()`
/// arrives after one full `period`. Callers map `()` to their domain message with a
/// non-capturing closure (`.map(|()| Message::Tick)`).
pub fn interval_subscription<K>(key: K, period: Duration) -> Subscription<()>
where
    K: Hash + Clone + Send + Sync + 'static,
{
    Subscription::run_with((key, period), |(_key, period)| {
        let period = *period;
        iced::stream::channel(4, async move |mut sender| {
            use futures::SinkExt as _;

            let mut ticker = tokio::time::interval(period);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            // Skip the immediate t=0 tick so callers observe regular period-spaced ticks.
            ticker.tick().await;

            loop {
                ticker.tick().await;
                if sender.send(()).await.is_err() {
                    break;
                }
            }
        })
    })
}

/// Creates a one-shot delayed [`Task`] that sleeps for `delay` on `SharedTokioExecutor` before
/// producing `message`.
pub fn delay_task<M>(delay: Duration, message: M) -> Task<M>
where
    M: Send + 'static,
{
    Task::perform(
        async move {
            tokio::time::sleep(delay).await;
        },
        move |()| message,
    )
}

#[cfg(test)]
#[path = "timers_tests.rs"]
mod tests;
