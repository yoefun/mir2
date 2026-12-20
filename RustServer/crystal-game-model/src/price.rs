//! 与 Shared/Data/ItemData.cs 的 Price、RepairPrice 一致。使用单精度并在同一位置截断。
//! 不依赖网络结构，客户端和服务端使用相同的报价及溢出判定。
#[derive(Clone, Copy, Debug)]
pub struct Price {
    pub base: u32,
    pub durability: u16,
    pub maximum: u16,
    pub current: u16,
    pub additions: usize,
}

fn amount(n: f32) -> Option<u32> {
    (n.is_finite() && n >= 0. && f64::from(n) <= f64::from(u32::MAX)).then_some(n as u32)
}

impl Price {
    fn adjusted(self, price: u32) -> Option<u32> {
        amount(price as f32 * (self.additions as f32 * 0.1 + 1.))
    }

    pub fn value(self, count: u16) -> Option<u32> {
        let mut price = self.base;
        if self.durability != 0 {
            let half = self.base as f32 / 2.;
            let wear = amount(self.maximum as f32 * (half / self.durability as f32))? as f32 / 2.;
            let fraction = if self.maximum == 0 {
                0.
            } else {
                f32::from(self.current.min(self.maximum)) / self.maximum as f32
            };
            price = amount(wear + wear * fraction + half)?;
        }
        self.adjusted(price)?.checked_mul(count.into())
    }

    pub fn buy(self, count: u16, rate: f32) -> Option<u32> {
        amount(self.value(count)? as f32 * rate)
    }

    pub fn repair(self, count: u16, rate: f32, special: bool, rental: bool) -> Option<u32> {
        if self.durability == 0 || self.maximum == 0 || self.current >= self.maximum {
            return None;
        }
        let half = self.base as f32 / 2.;
        let full = amount(self.maximum as f32 * (half / self.durability as f32) + half)?;
        let price = self
            .adjusted(full)?
            .checked_mul(count.into())?
            .checked_sub(self.value(count)?)?;
        let multiplier = if special { 3 } else { 1 } * if rental { 2 } else { 1 };
        amount(price.checked_mul(multiplier)? as f32 * rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wear_added_stats_rates_and_quantities_match_user_item() {
        let i = Price {
            base: 1000,
            durability: 1000,
            maximum: 800,
            current: 400,
            additions: 1,
        };
        assert_eq!(i.value(1), Some(880));
        assert_eq!(i.buy(1, 1.5), Some(1320));
        assert_eq!(i.repair(1, 1.5, false, false), Some(165));
        assert_eq!(i.repair(1, 1.5, true, true), Some(990));
        assert_eq!(i.buy(1, f32::NAN), None);
        assert_eq!(
            Price {
                base: u32::MAX,
                ..i
            }
            .buy(u16::MAX, 2.0),
            None
        );
        let pot = Price {
            base: 40,
            durability: 0,
            maximum: 0,
            current: 0,
            additions: 0,
        };
        assert_eq!(pot.buy(5, 1.25), Some(250));
        assert_eq!(pot.repair(1, 1., false, false), None);
    }
}
