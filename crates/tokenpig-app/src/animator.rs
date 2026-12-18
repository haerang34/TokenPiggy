use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Frame {
    Run { stage: u8, index: usize },
    Idle(u8),
    Error(u8),
    Exhausted,
}

pub const RUN_FRAMES: usize = 4;
pub const EXHAUSTED_STAGE: u8 = 5;

#[derive(Debug)]
pub struct Animator {
    frame: Frame,
    interval: Option<Duration>,
    next_frame: Option<Instant>,
}

impl Animator {
    pub fn new() -> Self {
        Self {
            frame: Frame::Idle(0),
            interval: None,
            next_frame: None,
        }
    }

    pub fn update(&mut self, stage: u8, rate: f64, error: bool, now: Instant) {
        self.frame = match (stage, rate, error) {
            (EXHAUSTED_STAGE.., _, _) => Frame::Exhausted,
            (_, _, true) => Frame::Error(stage),
            (_, rate, _) if rate > 0.0 => {
                let index = match self.frame {
                    Frame::Run { index, .. } => index,
                    _ => 0,
                };
                Frame::Run { stage, index }
            }
            _ => Frame::Idle(stage),
        };

        if !matches!(self.frame, Frame::Run { .. }) {
            self.interval = None;
            self.next_frame = None;
            return;
        }
        let interval = frame_interval(rate);
        if self.interval != Some(interval) {
            self.interval = Some(interval);
            self.next_frame = Some(now + interval);
        }
    }

    pub fn tick(&mut self, now: Instant) {
        if let (Frame::Run { stage, index }, Some(next), Some(interval)) =
            (self.frame, self.next_frame, self.interval)
        {
            if now >= next {
                self.frame = Frame::Run {
                    stage,
                    index: (index + 1) % RUN_FRAMES,
                };
                self.next_frame = Some(now + interval);
            }
        }
    }

    pub fn frame(&self) -> Frame {
        self.frame
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.next_frame
    }
}

fn frame_interval(rate: f64) -> Duration {
    let milliseconds = (300.0 / (1.0 + (1.0 + rate / 1000.0).log2())).clamp(80.0, 300.0);
    Duration::from_secs_f64(milliseconds / 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_matches_formula_and_clamps_at_high_usage() {
        assert_eq!(frame_interval(0.0), Duration::from_millis(300));
        assert_eq!(frame_interval(1000.0), Duration::from_millis(150));
        assert_eq!(frame_interval(3000.0), Duration::from_millis(100));
        assert_eq!(frame_interval(11_800.0), Duration::from_millis(80));
        assert_eq!(frame_interval(1e9), Duration::from_millis(80));
    }

    #[test]
    fn idle_error_and_exhausted_stop_frame_timer() {
        let now = Instant::now();
        let mut animator = Animator::new();
        animator.update(2, 1000.0, false, now);
        assert_eq!(animator.frame(), Frame::Run { stage: 2, index: 0 });
        let next = now + Duration::from_millis(150);
        assert_eq!(animator.deadline(), Some(next));
        animator.tick(next - Duration::from_millis(1));
        assert_eq!(animator.frame(), Frame::Run { stage: 2, index: 0 });
        animator.tick(next);
        assert_eq!(animator.frame(), Frame::Run { stage: 2, index: 1 });
        animator.update(3, 1000.0, true, now);
        assert_eq!(animator.frame(), Frame::Error(3));
        assert_eq!(animator.deadline(), None);
        animator.update(4, 0.0, false, now);
        assert_eq!(animator.frame(), Frame::Idle(4));
        assert_eq!(animator.deadline(), None);
        animator.update(5, 1000.0, true, now);
        assert_eq!(animator.frame(), Frame::Exhausted);
        assert_eq!(animator.deadline(), None);
    }

    #[test]
    fn switching_body_size_preserves_running_cadence_and_cycle() {
        let now = Instant::now();
        let mut animator = Animator::new();
        animator.update(0, 1000.0, false, now);
        animator.tick(animator.deadline().unwrap());
        let deadline = animator.deadline();
        animator.update(4, 1000.0, false, now);
        assert_eq!(animator.deadline(), deadline);
        assert_eq!(animator.frame(), Frame::Run { stage: 4, index: 1 });
        for index in [2, 3, 0] {
            animator.tick(animator.deadline().unwrap());
            assert_eq!(animator.frame(), Frame::Run { stage: 4, index });
        }
    }
}
