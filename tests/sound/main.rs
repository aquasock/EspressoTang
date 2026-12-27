// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel's sample rate converter and volume on the PC.
//!
//!     tests/sound/run.sh

#[path = "../../kernel/src/sound/convert.rs"]
mod convert;
use convert::{gain, word, Convert, MOST, OWN_RATE};

const OUT: f64 = 75e6 / 1536.0;

fn converted(rate: u32, pairs: impl Iterator<Item = [i16; 2]>) -> Vec<[i16; 2]> {
    let (mut c, mut out) = (Convert::new(rate).unwrap(), Vec::new());
    for pair in pairs {
        let before = out.len();
        c.feed(pair, |p| out.push(p));
        assert!(out.len() - before <= MOST, "{} at once", out.len() - before);
    }
    out
}

fn sine(rate: f64, hz: f64, peak: f64, n: usize) -> i16 {
    (peak * (std::f64::consts::TAU * hz * n as f64 / rate).sin()).round() as i16
}

/// How far below a sine all else is, in dB, and the sine's peak.
fn purity(samples: &[f64], hz: f64) -> (f64, f64) {
    let n = samples.len() as f64;
    let turn = std::f64::consts::TAU * hz / OUT;
    let (mut s, mut c) = (0.0, 0.0);
    for (i, x) in samples.iter().enumerate() {
        s += x * (turn * i as f64).sin() * 2.0 / n;
        c += x * (turn * i as f64).cos() * 2.0 / n;
    }
    let rest: f64 = samples.iter().enumerate().map(|(i, x)| {
        let t = turn * i as f64;
        (x - s * t.sin() - c * t.cos()).powi(2)
    }).sum::<f64>() / n;
    let peak = s.hypot(c);
    (10.0 * (peak * peak / 2.0 / rest).log10(), peak)
}

fn main() {
    // The unit's own rate: the same samples, two later.
    let noise = |n: usize| [(n * 40503 % 65536) as u16 as i16, (n * 30011 % 65536) as u16 as i16];
    let out = converted(OWN_RATE, (0..5000).map(noise));
    assert_eq!(out.len(), 5000);
    assert!((2..5000).all(|n| out[n] == noise(n - 2)), "the unit's own rate is changed");

    for rate in [4000, 8000, 11025, 16000, 22050, 32000, 44100, 48000] {
        let seconds = 8;
        let out = converted(rate, (0..rate as usize * seconds).map(|n| {
            [sine(rate as f64, 440.0, 20000.0, n), sine(rate as f64, 1000.0, 10000.0, n)]
        }));
        let wanted = OUT * seconds as f64;
        assert!((out.len() as f64 - wanted).abs() <= 2.0, "{rate}: {} pairs, not {wanted}", out.len());
        for (side, hz, peak) in [(0, 440.0, 20000.0), (1, 1000.0, 10000.0)] {
            let samples: Vec<f64> = out[100..].iter().map(|p| p[side] as f64).collect();
            let (db, got) = purity(&samples, hz);
            println!("{rate:6} Hz, {hz:4} Hz on side {side}: {db:.1} dB clean, peak {got:.0} of {peak}");
            if rate >= 32000 {
                assert!(db > 60.0 && (got / peak - 1.0).abs() < 0.01);
            }
        }
    }
    // The loudest there is does not wrap round.
    let loud = converted(44100, (0..2000).map(|n| if n / 20 % 2 == 0 { [i16::MAX; 2] } else { [i16::MIN; 2] }));
    let turns = loud[8..].windows(2).filter(|w| (w[0][0] < 0) != (w[1][0] < 0)).count();
    assert_eq!(turns, 99, "one at each edge");
    assert!(loud.iter().any(|p| p[0] == i16::MAX) && loud.iter().any(|p| p[0] == i16::MIN));

    assert_eq!([0, 50, 75, 85, 100].map(gain), [0, 64, 144, 185, 256]);        // TinyNES's test_volume.sh
    assert_eq!(word([-2, 3], 256), 0xfffe_0003);
    assert_eq!(word([i16::MIN, i16::MAX], 256), 0x8000_7fff);
    assert_eq!(word([-20000, 20000], 64), (-5000i16 as u16 as u32) << 16 | 5000);
    assert_eq!(word([-20000, 20000], 0), 0);
    for rate in [0, 3999, OWN_RATE + 1, 96000, u32::MAX] {
        assert!(Convert::new(rate).is_none());
    }
    println!("PASS");
}
