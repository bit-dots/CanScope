use std::str::FromStr;

use canscope_core::CanFrame;

const fn make_hex_nibble_table() -> [u8; 256] {
    let mut table = [u8::MAX; 256];
    let mut digit = 0;
    while digit < 10 {
        table[b'0' as usize + digit] = digit as u8;
        digit += 1;
    }

    let mut value = 0;
    while value < 6 {
        table[b'a' as usize + value] = (value + 10) as u8;
        table[b'A' as usize + value] = (value + 10) as u8;
        value += 1;
    }
    table
}

static HEX_NIBBLE: [u8; 256] = make_hex_nibble_table();

fn parse_decimal<T: FromStr>(token: &[u8]) -> Result<T, ()> {
    std::str::from_utf8(token)
        .map_err(|_| ())?
        .parse()
        .map_err(|_| ())
}

fn parse_hex(token: &[u8]) -> Result<u32, ()> {
    if token.is_empty() {
        return Err(());
    }
    token.iter().try_fold(0u32, |value, byte| {
        let nibble = HEX_NIBBLE[*byte as usize];
        if nibble == u8::MAX {
            return Err(());
        }
        value
            .checked_mul(16)
            .and_then(|value| value.checked_add(u32::from(nibble)))
            .ok_or(())
    })
}

fn parse_hex_byte(token: &[u8]) -> Result<u8, ()> {
    if token.len() != 2 {
        return Err(());
    }
    let high = HEX_NIBBLE[token[0] as usize];
    let low = HEX_NIBBLE[token[1] as usize];
    if high == u8::MAX || low == u8::MAX {
        return Err(());
    }
    Ok((high << 4) | low)
}

struct Tokens<'a> {
    line: &'a [u8],
    offset: usize,
}

impl<'a> Tokens<'a> {
    fn new(line: &'a [u8]) -> Self {
        Self { line, offset: 0 }
    }

    fn next(&mut self) -> Option<&'a [u8]> {
        while self
            .line
            .get(self.offset)
            .is_some_and(u8::is_ascii_whitespace)
        {
            self.offset += 1;
        }
        let start = self.offset;
        while self
            .line
            .get(self.offset)
            .is_some_and(|byte| !byte.is_ascii_whitespace())
        {
            self.offset += 1;
        }
        (self.offset > start).then_some(&self.line[start..self.offset])
    }
}

pub(crate) fn parse_can_frame_line(line: &[u8]) -> Result<CanFrame, ()> {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let mut tokens = Tokens::new(line);

    let timestamp = parse_decimal::<f64>(tokens.next().ok_or(())?)?;
    if !timestamp.is_finite() {
        return Err(());
    }
    let second = tokens.next().ok_or(())?;
    if second.eq_ignore_ascii_case(b"CANFD") {
        parse_canfd(timestamp, &mut tokens)
    } else {
        parse_classic_can(timestamp, second, &mut tokens)
    }
}

fn parse_classic_can(
    timestamp: f64,
    channel: &[u8],
    tokens: &mut Tokens<'_>,
) -> Result<CanFrame, ()> {
    let bus_id = parse_decimal::<u8>(channel)?.saturating_sub(1);
    let can_id_token = tokens.next().ok_or(())?;
    let (can_id_token, explicit_extended) = can_id_token
        .strip_suffix(b"x")
        .or_else(|| can_id_token.strip_suffix(b"X"))
        .map_or((can_id_token, false), |digits| (digits, true));
    let can_id = parse_hex(can_id_token)?;
    if can_id > 0x1fff_ffff {
        return Err(());
    }
    let is_tx = match tokens.next().ok_or(())? {
        direction if direction.eq_ignore_ascii_case(b"tx") => true,
        direction if direction.eq_ignore_ascii_case(b"rx") => false,
        _ => return Err(()),
    };
    let is_remote = match tokens.next().ok_or(())? {
        b"d" => false,
        b"r" => true,
        _ => return Err(()),
    };
    let dlc = parse_decimal::<u8>(tokens.next().ok_or(())?)?;
    if dlc > 8 {
        return Err(());
    }

    let mut data = [0; 64];
    if !is_remote {
        for byte in data.iter_mut().take(usize::from(dlc)) {
            *byte = parse_hex_byte(tokens.next().ok_or(())?)?;
        }
    }

    Ok(CanFrame {
        timestamp,
        bus_id,
        can_id,
        is_extended: explicit_extended || can_id > 0x7ff,
        is_remote,
        is_fd: false,
        is_brs: false,
        is_error: false,
        is_tx,
        dlc,
        data,
    })
}

fn canfd_byte_count(dlc: u8) -> Option<usize> {
    match dlc {
        0..=8 => Some(dlc as usize),
        9 => Some(12),
        10 => Some(16),
        11 => Some(20),
        12 => Some(24),
        13 => Some(32),
        14 => Some(48),
        15 => Some(64),
        _ => None,
    }
}

fn parse_canfd(timestamp: f64, tokens: &mut Tokens<'_>) -> Result<CanFrame, ()> {
    let bus_id = parse_decimal::<u8>(tokens.next().ok_or(())?)?.saturating_sub(1);
    let can_id_token = tokens.next().ok_or(())?;
    let (can_id_token, explicit_extended) = can_id_token
        .strip_suffix(b"x")
        .or_else(|| can_id_token.strip_suffix(b"X"))
        .map_or((can_id_token, false), |digits| (digits, true));
    let can_id = parse_hex(can_id_token)?;
    if can_id > 0x1fff_ffff {
        return Err(());
    }
    let is_tx = match tokens.next().ok_or(())? {
        direction if direction.eq_ignore_ascii_case(b"tx") => true,
        direction if direction.eq_ignore_ascii_case(b"rx") => false,
        _ => return Err(()),
    };
    let is_brs = match tokens.next().ok_or(())? {
        b"0" => false,
        b"1" => true,
        _ => return Err(()),
    };
    match tokens.next().ok_or(())? {
        b"0" | b"1" => {}
        _ => return Err(()),
    }
    match tokens.next().ok_or(())? {
        value if value.eq_ignore_ascii_case(b"d") => {}
        _ => return Err(()),
    }
    let dlc = parse_decimal::<u8>(tokens.next().ok_or(())?)?;
    let byte_count = canfd_byte_count(dlc).ok_or(())?;
    if parse_decimal::<usize>(tokens.next().ok_or(())?)? != byte_count {
        return Err(());
    }

    let mut data = [0; 64];
    for byte in data.iter_mut().take(byte_count) {
        *byte = parse_hex_byte(tokens.next().ok_or(())?)?;
    }

    Ok(CanFrame {
        timestamp,
        bus_id,
        can_id,
        is_extended: explicit_extended || can_id > 0x7ff,
        is_remote: false,
        is_fd: true,
        is_brs,
        is_error: false,
        is_tx,
        dlc: byte_count as u8,
        data,
    })
}
