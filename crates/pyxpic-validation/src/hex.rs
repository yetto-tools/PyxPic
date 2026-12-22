//! Lectura de un HEX de Intel (palabras de 14 bits del PIC16: dirección de byte / 2) y SHA-256, para identificar el firmware con que se hizo una captura.

pub fn parse_hex(text: &str) -> Result<Vec<(u32, u16)>, String> {
    let mut words: Vec<(u32, u16)> = Vec::new();
    let mut upper: u32 = 0;
    let mut bytes: Vec<(u32, u8)> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let body = line.strip_prefix(':').ok_or(format!("línea {}: falta ':'", n + 1))?;
        let raw: Vec<u8> = (0..body.len() / 2).map(|i| u8::from_str_radix(&body[2 * i..2 * i + 2], 16).map_err(|_| format!("línea {}: hexadecimal inválido", n + 1))).collect::<Result<_, _>>()?;
        if raw.len() < 5 || raw.len() != raw[0] as usize + 5 || raw.iter().fold(0u8, |a, b| a.wrapping_add(*b)) != 0 {
            return Err(format!("línea {}: longitud o suma de verificación incorrectas", n + 1));
        }
        let addr = u32::from(raw[1]) << 8 | u32::from(raw[2]);
        match raw[3] {
            0 => bytes.extend(raw[4..4 + raw[0] as usize].iter().enumerate().map(|(i, b)| (upper + addr + i as u32, *b))),
            1 => break,
            4 => upper = (u32::from(raw[4]) << 8 | u32::from(raw[5])) << 16,
            _ => {}
        }
    }
    bytes.sort();
    for pair in bytes.chunks(2) {
        if let [(a, lo), (b, hi)] = pair {
            if a % 2 == 0 && *b == a + 1 {
                words.push((a / 2, u16::from(*lo) | u16::from(*hi) << 8));
            }
        }
    }
    if words.is_empty() {
        return Err("el HEX no trae datos".into());
    }
    Ok(words)
}

/// Escribe un HEX de Intel de 16 bytes por registro a partir de palabras (dirección de palabra, valor de 14 bits). Es determinista: el mismo programa da siempre el mismo SHA-256.
pub fn write_hex(words: &[(u32, u16)]) -> String {
    let mut w: Vec<(u32, u16)> = words.to_vec();
    w.sort();
    let mut out = String::new();
    let mut i = 0;
    let mut upper = 0u32;
    while i < w.len() {
        let addr = w[i].0 * 2;
        if addr >> 16 != upper {
            upper = addr >> 16;
            out += &record(0, 4, &[(upper >> 8) as u8, upper as u8]);
        }
        // palabras consecutivas que quepan en el mismo segmento de 64 KiB, hasta 8 por registro
        let mut bytes = Vec::new();
        let mut j = i;
        while j < w.len() && j - i < 8 && w[j].0 == w[i].0 + (j - i) as u32 && (w[j].0 * 2) >> 16 == upper {
            bytes.extend([w[j].1 as u8, (w[j].1 >> 8) as u8]);
            j += 1;
        }
        out += &record(addr & 0xFFFF, 0, &bytes);
        i = j;
    }
    out + &record(0, 1, &[])
}

fn record(addr: u32, kind: u8, data: &[u8]) -> String {
    let mut raw = vec![data.len() as u8, (addr >> 8) as u8, addr as u8, kind];
    raw.extend(data);
    let sum = raw.iter().fold(0u8, |a, b| a.wrapping_add(*b));
    raw.push(0u8.wrapping_sub(sum));
    format!(":{}\n", raw.iter().map(|b| format!("{b:02X}")).collect::<String>())
}

pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend((data.len() as u64 * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}
