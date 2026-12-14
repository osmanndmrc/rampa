//! Recognizes a four or five finger pinch from raw finger positions.

use std::ops::RangeInclusive;

const FINGERS: RangeInclusive<usize> = 4..=5;
/// Finger spread, relative to the start, at which a gesture is recognized.
const PINCHED: f64 = 0.75;
const SPREAD: f64 = 1.3;
/// Positions are normalized to 0..1 on both axes, but trackpads are wider
/// than they are tall.
const ASPECT: f64 = 1.5;
/// Slower movement is a resting hand, not a gesture.
const MAX_SECONDS: f64 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pinch {
    In,
    Out,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Finger {
    pub id: i32,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Default)]
pub struct Recognizer {
    start: Option<Start>,
    /// One gesture fires once, until every finger is lifted.
    fired: bool,
}

#[derive(Debug)]
struct Start {
    ids: Vec<i32>,
    spread: f64,
    time: f64,
}

impl Recognizer {
    /// Takes all fingers on the trackpad at `time`, in seconds.
    pub fn update(&mut self, fingers: &[Finger], time: f64) -> Option<Pinch> {
        if fingers.is_empty() {
            *self = Self::default();
            return None;
        }
        if self.fired || !FINGERS.contains(&fingers.len()) {
            self.start = None;
            return None;
        }

        let mut ids: Vec<_> = fingers.iter().map(|finger| finger.id).collect();
        ids.sort_unstable();
        let spread = spread(fingers);
        let Some(start) = self
            .start
            .as_ref()
            .filter(|start| start.ids == ids && time - start.time <= MAX_SECONDS)
        else {
            // A finger landed or lifted: distances are not comparable anymore.
            self.start = Some(Start { ids, spread, time });
            return None;
        };

        let pinch = if spread < start.spread * PINCHED {
            Pinch::In
        } else if spread > start.spread * SPREAD {
            Pinch::Out
        } else {
            return None;
        };
        self.fired = true;
        Some(pinch)
    }
}

/// Mean distance of the fingers from their centre.
fn spread(fingers: &[Finger]) -> f64 {
    let count = fingers.len() as f64;
    let x = fingers.iter().map(|finger| finger.x).sum::<f64>() / count;
    let y = fingers.iter().map(|finger| finger.y).sum::<f64>() / count;
    let distance = |finger: &Finger| ((finger.x - x) * ASPECT).hypot(finger.y - y);
    fingers.iter().map(distance).sum::<f64>() / count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hand(count: i32, size: f64, shift: f64) -> Vec<Finger> {
        (0..count)
            .map(|id| {
                let angle = f64::from(id) * 1.3;
                Finger {
                    id,
                    x: 0.5 + shift + size * angle.cos(),
                    y: 0.5 + size * angle.sin(),
                }
            })
            .collect()
    }

    /// Feeds hands 10 ms apart and returns everything recognized.
    fn run(recognizer: &mut Recognizer, hands: &[Vec<Finger>]) -> Vec<Pinch> {
        let hands = hands.iter().enumerate();
        hands
            .filter_map(|(step, hand)| recognizer.update(hand, step as f64 * 0.01))
            .collect()
    }

    fn scaling(count: i32, sizes: [f64; 4]) -> Vec<Vec<Finger>> {
        sizes.iter().map(|size| hand(count, *size, 0.0)).collect()
    }

    #[test]
    fn recognizes_both_directions_once() {
        for count in [4, 5] {
            let closing = scaling(count, [0.3, 0.25, 0.2, 0.1]);
            assert_eq!(run(&mut Recognizer::default(), &closing), [Pinch::In]);
            let opening = scaling(count, [0.1, 0.12, 0.2, 0.3]);
            assert_eq!(run(&mut Recognizer::default(), &opening), [Pinch::Out]);
        }
    }

    #[test]
    fn ignores_pinches_with_fewer_fingers() {
        for count in [2, 3] {
            let hands = scaling(count, [0.3, 0.25, 0.2, 0.1]);
            assert!(run(&mut Recognizer::default(), &hands).is_empty());
        }
    }

    #[test]
    fn ignores_four_finger_swipes() {
        let hands: Vec<_> = (0..20)
            .map(|step| hand(4, 0.2, f64::from(step) * 0.02))
            .collect();
        assert!(run(&mut Recognizer::default(), &hands).is_empty());
    }

    #[test]
    fn lifting_a_finger_is_not_a_pinch() {
        let mut hands = vec![hand(5, 0.3, 0.0)];
        hands.push(hands[0][1..].to_vec());
        assert!(run(&mut Recognizer::default(), &hands).is_empty());
    }

    #[test]
    fn fires_again_only_after_all_fingers_lift() {
        let mut recognizer = Recognizer::default();
        let closing = scaling(4, [0.3, 0.25, 0.2, 0.1]);
        assert_eq!(run(&mut recognizer, &closing), [Pinch::In]);
        assert!(run(&mut recognizer, &scaling(4, [0.1, 0.2, 0.3, 0.3])).is_empty());
        recognizer.update(&hand(1, 0.1, 0.0), 1.0);
        assert!(run(&mut recognizer, &closing).is_empty());
        recognizer.update(&[], 2.0);
        assert_eq!(run(&mut recognizer, &closing), [Pinch::In]);
    }

    #[test]
    fn ignores_a_slowly_drifting_hand() {
        let mut recognizer = Recognizer::default();
        for step in 0..10 {
            let size = 0.3 - f64::from(step) * 0.02;
            let found = recognizer.update(&hand(4, size, 0.0), f64::from(step));
            assert_eq!(found, None);
        }
    }
}
