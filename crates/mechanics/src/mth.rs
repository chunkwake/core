//! Приближения `net.minecraft.util.Mth`, чьи последние знаки видны в мире.

/// `180 / PI` в том виде, в каком его пишет ваниль: через `float`.
pub const DEGREES: f64 = 57.2957763671875;

/// `Mth.atan2`: табличное приближение ванили, не `f64::atan2`. Расходится с
/// точным в последних знаках, и за сотню тиков это сдвигает моба на сотые блока.
pub fn atan2(mut y: f64, mut x: f64) -> f64 {
    static TABS: std::sync::OnceLock<(Vec<f64>, Vec<f64>)> = std::sync::OnceLock::new();
    let (asin_tab, cos_tab) = TABS.get_or_init(|| {
        (0..257)
            .map(|i| {
                let a = (f64::from(i) / 256.0).asin();
                (a, a.cos())
            })
            .unzip()
    });
    let len2 = x * x + y * y;
    if len2.is_nan() {
        return f64::NAN;
    }
    let neg_y = y < 0.0;
    if neg_y {
        y = -y;
    }
    let neg_x = x < 0.0;
    if neg_x {
        x = -x;
    }
    let swap = y > x;
    if swap {
        std::mem::swap(&mut x, &mut y);
    }
    // `fastInvSqrt`.
    let inv = {
        let half = 0.5 * len2;
        let v = f64::from_bits(6910469410427058090u64.wrapping_sub(len2.to_bits() >> 1));
        v * (1.5 - half * v * v)
    };
    x *= inv;
    y *= inv;
    let frac_bias = f64::from_bits(4805340802404319232);
    let biased = frac_bias + y;
    let i = biased.to_bits() as i32 as usize;
    let d5 = biased - frac_bias;
    let d6 = y * cos_tab[i] - x * d5;
    let mut r = asin_tab[i] + (6.0 + d6 * d6) * d6 * 0.16666666666666666;
    if swap {
        r = std::f64::consts::FRAC_PI_2 - r;
    }
    if neg_x {
        r = std::f64::consts::PI - r;
    }
    if neg_y {
        r = -r;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atan2_is_close_but_covers_every_quadrant() {
        for i in 0..63 {
            let a = f64::from(i) / 10.0 - 3.1;
            let got = atan2(a.sin(), a.cos());
            assert!((got - a).abs() < 2.0e-3, "{a}: {got}");
        }
        assert_eq!(atan2(0.0, 1.0), 0.0);
        assert!(atan2(f64::NAN, 1.0).is_nan());
    }
}
