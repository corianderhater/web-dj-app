//! A tempo of its own that decks can follow instead of the master deck.

/// Keeps running whether or not it leads. While a deck leads, the clock goes along with
/// it, so that taking over is not heard.
pub(crate) struct Clock {
    pub bpm: f64,
    pub pulse: f64,
    /// A pulse on which a bar started.
    down: f64,
    /// Bar length in pulses.
    pub beats: u32,
    pub leads: bool,
}

impl Clock {
    pub fn new() -> Self {
        Self { bpm: 120.0, pulse: 0.0, down: 0.0, beats: 4, leads: false }
    }

    pub fn advance(&mut self, seconds: f64) {
        self.pulse += self.bpm / 60.0 * seconds;
    }

    pub fn downbeat(&self) -> f64 {
        self.pulse - self.beat()
    }

    /// Pulses since the bar started.
    pub fn beat(&self) -> f64 {
        (self.pulse - self.down).rem_euclid(self.beats as f64)
    }

    /// Goes where the master deck is.
    pub fn follow(&mut self, pulse: f64, down: f64, beats: u32) {
        (self.pulse, self.down, self.beats) = (pulse, down, beats.max(1));
    }

    /// Fits the clock to a deck that is `since` of its own pulses into a bar of `beats`,
    /// and plays `num` pulses to `den` of the clock.
    pub fn fit(&mut self, since: f64, beats: u32, num: u32, den: u32) {
        // The shortest whole number of clock beats that is a whole number of its bars.
        let (n, mut a, mut b) = (beats.max(1) * den, beats.max(1) * den, num);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        self.follow(since * den as f64 / num as f64, 0.0, n / a);
    }
}
