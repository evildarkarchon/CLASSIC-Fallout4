use std::time::Duration;

use super::*;

#[test]
fn timer_helpers_construct_subscription_and_delay_task_cleanly() {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Msg {
        Tick,
        Clear,
    }

    let _sub = interval_subscription("test-timer", Duration::from_millis(250)).map(|()| Msg::Tick);
    let _task = delay_task(Duration::from_millis(50), Msg::Clear);
}
