#![no_std]
#![no_main]

use libc::{arg, close, gettimeofday, open, println, settimeofday, timeval, uptime_ms, write, O_WRONLY};

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// "YYYY-MM-DD HH:MM[:SS]" in UTC, or "@SECONDS" since 1970.
fn parse(text: &str) -> Option<u64> {
    if let Some(seconds) = text.strip_prefix('@') {
        return seconds.parse().ok();
    }
    let (date, time) = text.trim().split_once([' ', 'T'])?;
    let mut n = date.splitn(3, '-').chain(time.splitn(3, ':')).map(|s| s.parse::<u64>().ok());
    let mut next = || n.next()?;
    let (year, month, day, hour, minute) = (next()?, next()?, next()?, next()?, next()?);
    let second = if time.matches(':').count() == 2 { next()? } else { 0 };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let most = match month {
        2 => 28 + leap as u64,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if !(2000..2200).contains(&year) || !(1..=most).contains(&day) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 719468;
    Some(days * 86400 + hour * 3600 + minute * 60 + second)
}

/// The clock chip, and with it the system's time; that alone without a chip.
fn set(seconds: u64) -> i32 {
    let fd = open("/dev/rtc", O_WRONLY) as i32;
    let mut digits = [0u8; 20];
    let (mut at, mut n) = (digits.len(), seconds);
    while at == digits.len() || n != 0 {
        at -= 1;
        digits[at] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    let kept = fd >= 0 && write(fd, &digits[at..]) > 0;
    close(fd);
    if kept {
        return 0;
    }
    if seconds > i32::MAX as u64 || settimeofday(&timeval { tv_sec: seconds as i32, tv_usec: 0 }) != 0 {
        println!("date: the time was not set");
        return 1;
    }
    println!("date: the clock on the I2C bus was not set, so this lasts until the power is cut");
    0
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    if argc > 1 {
        let word = |i| if i < argc { unsafe { arg(argv, i) } } else { "" };
        match parse(word(2)) {
            Some(seconds) if argc == 3 && word(1) == "-s" => {
                if set(seconds) != 0 {
                    return 1;
                }
            }
            _ => {
                println!("usage: date [-s \"YYYY-MM-DD HH:MM:SS\" | -s @SECONDS], in UTC");
                return 2;
            }
        }
    }
    let mut tv = timeval { tv_sec: 0, tv_usec: 0 };
    let res = gettimeofday(&mut tv);

    if res == 0 && tv.tv_sec >= 1577836800 {
        // Epoch seconds >= 2020-01-01
        let secs = tv.tv_sec as u64;
        let days = secs / 86400;
        let day_secs = secs % 86400;

        let hours = day_secs / 3600;
        let mins = (day_secs % 3600) / 60;
        let s = day_secs % 60;

        // 1970-01-01 was Thursday (index 4)
        let wday = ((days + 4) % 7) as usize;

        // Howard Hinnant's algorithm
        let z = days + 719468;
        let era = z / 146097;
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = y + if m <= 2 { 1 } else { 0 };

        let m_idx = (m - 1).min(11) as usize;
        println!(
            "{} {} {:02} {:02}:{:02}:{:02} UTC {}",
            DAYS[wday], MONTHS[m_idx], d, hours, mins, s, year
        );
    } else {
        let ms = uptime_ms();
        let sec = ms / 1000;
        let min = sec / 60;
        let hours = min / 60;
        let days = hours / 24;
        println!(
            "Thu Jan  1 00:00:{:02} UTC 1970 (clock unsynchronized, uptime: {}d {:02}:{:02}:{:02})",
            sec % 60, days, hours % 24, min % 60, sec % 60
        );
    }
    0
}
