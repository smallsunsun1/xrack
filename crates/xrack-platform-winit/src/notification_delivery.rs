use std::collections::VecDeque;

#[derive(Default)]
pub(crate) struct RecentDeliveries(VecDeque<(String, u64)>);

impl RecentDeliveries {
    pub(crate) fn record(&mut self, id: String, delivered_at: f64) -> bool {
        const MAX_DELIVERIES: usize = 32;
        let delivery = (id, delivered_at.to_bits());
        if self.0.contains(&delivery) {
            return false;
        }
        if self.0.len() == MAX_DELIVERIES {
            self.0.pop_front();
        }
        self.0.push_back(delivery);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::RecentDeliveries;

    #[test]
    fn notification_responses_are_deduplicated_per_delivery() {
        let mut recent = RecentDeliveries::default();
        assert!(recent.record("plants".into(), 120.0));
        assert!(recent.record("shopping".into(), 120.0));
        assert!(!recent.record("plants".into(), 120.0));
        assert!(recent.record("plants".into(), 121.0));
        assert!(!recent.record("plants".into(), 121.0));
    }
}
