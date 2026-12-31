#[derive(Default)]
pub struct Distance {
    fraction: f64,
}

impl Distance {
    pub fn advance(&mut self, dx: f64, dy: f64) -> Option<u64> {
        let distance = self.fraction + dx.hypot(dy);
        if !distance.is_finite() {
            return None;
        }
        self.fraction = distance.fract();
        let units = distance.trunc() as u64;
        (units > 0).then_some(units)
    }
}
