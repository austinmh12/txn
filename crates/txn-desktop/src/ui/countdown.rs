//! A repeating timer owned by a view, used for the 30-second version poll.
//!
//! [`repeat_every`] returns the gpui [`Task`] that runs the loop. Keep it in
//! a field: replacing it with a new one restarts the countdown, and dropping
//! it stops the timer.

use std::time::Duration;

use gpui_kit::{Context, Task, Window};

/// Calls `tick` on the view every `period`, for as long as the returned task
/// is kept and the window is open.
pub fn repeat_every<T: 'static>(
    period: Duration,
    window: &Window,
    cx: &mut Context<T>,
    tick: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        loop {
            cx.background_executor().timer(period).await;
            let ticked = this.update_in(cx, |this, window, cx| tick(this, window, cx));
            // The view or its window is gone, so nothing is left to tick.
            if ticked.is_err() {
                break;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Entity, IntoElement, Render, TestAppContext, VisualTestContext, div};

    use super::*;

    const PERIOD: Duration = Duration::from_secs(60);

    /// A view counting its ticks.
    struct Ticker {
        ticks: u32,
        timer: Option<Task<()>>,
    }

    impl Ticker {
        fn start(&mut self, window: &Window, cx: &mut Context<Self>) {
            self.timer = Some(repeat_every(PERIOD, window, cx, |this, _, _| {
                this.ticks += 1;
            }));
        }
    }

    impl Render for Ticker {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn mount(cx: &mut TestAppContext) -> (Entity<Ticker>, &mut VisualTestContext) {
        let (ticker, cx) = cx.add_window_view(|window, cx| {
            let mut ticker = Ticker {
                ticks: 0,
                timer: None,
            };
            ticker.start(window, cx);
            ticker
        });
        (ticker, cx)
    }

    fn wait(cx: &mut VisualTestContext, time: Duration) {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    }

    fn ticks(ticker: &Entity<Ticker>, cx: &mut VisualTestContext) -> u32 {
        ticker.read_with(cx, |ticker, _| ticker.ticks)
    }

    #[gpui_kit::test]
    fn does_not_tick_before_the_period(cx: &mut TestAppContext) {
        let (ticker, cx) = mount(cx);
        wait(cx, Duration::from_secs(59));
        assert_eq!(ticks(&ticker, cx), 0);
    }

    #[gpui_kit::test]
    fn ticks_once_the_period_passes(cx: &mut TestAppContext) {
        let (ticker, cx) = mount(cx);
        wait(cx, PERIOD);
        assert_eq!(ticks(&ticker, cx), 1);
    }

    #[gpui_kit::test]
    fn keeps_ticking_every_period(cx: &mut TestAppContext) {
        let (ticker, cx) = mount(cx);
        wait(cx, PERIOD);
        wait(cx, PERIOD);
        wait(cx, PERIOD);
        assert_eq!(ticks(&ticker, cx), 3);
    }

    #[gpui_kit::test]
    fn replacing_the_task_restarts_the_countdown(cx: &mut TestAppContext) {
        let (ticker, cx) = mount(cx);
        wait(cx, Duration::from_secs(40));
        ticker.update_in(cx, |ticker, window, cx| ticker.start(window, cx));
        wait(cx, Duration::from_secs(40));
        assert_eq!(ticks(&ticker, cx), 0);
    }

    #[gpui_kit::test]
    fn restarted_countdown_ticks_a_full_period_later(cx: &mut TestAppContext) {
        let (ticker, cx) = mount(cx);
        wait(cx, Duration::from_secs(40));
        ticker.update_in(cx, |ticker, window, cx| ticker.start(window, cx));
        wait(cx, PERIOD);
        assert_eq!(ticks(&ticker, cx), 1);
    }

    #[gpui_kit::test]
    fn dropping_the_task_stops_it(cx: &mut TestAppContext) {
        let (ticker, cx) = mount(cx);
        ticker.update(cx, |ticker, _| ticker.timer = None);
        wait(cx, PERIOD);
        assert_eq!(ticks(&ticker, cx), 0);
    }
}
