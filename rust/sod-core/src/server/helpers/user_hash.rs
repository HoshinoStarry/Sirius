//! Exact Rust port of server-of-dreams/helpers/user_hash.py

fn base9(mut x: i64) -> String {
    if x < 9 {
        return x.to_string();
    }
    let mut digits = Vec::new();
    while x > 0 {
        digits.push(char::from_digit((x % 9) as u32, 10).unwrap());
        x /= 9;
    }
    digits.into_iter().rev().collect()
}

fn sbox_for(idx: char) -> Option<&'static str> {
    match idx {
        '0' => Some("187320496"),
        '1' => Some("072368941"),
        '2' => Some("724396108"),
        '3' => Some("274619083"),
        '4' => Some("743901826"),
        '6' => Some("102394768"),
        '7' => Some("082416793"),
        '8' => Some("842309716"),
        '9' => Some("923864701"),
        _ => None,
    }
}

fn paddings_for(idx: char) -> (&'static str, &'static str) {
    match idx {
        '0' => ("19875", "520"),
        '1' => ("37805", "592"),
        '2' => ("02415", "593"),
        '3' => ("67215", "548"),
        '4' => ("74685", "523"),
        '6' => ("80725", "549"),
        '7' => ("82305", "541"),
        '8' => ("31685", "592"),
        '9' => ("82635", "574"),
        _ => ("19875", "520"),
    }
}

pub fn hash_id(user_id: i64) -> String {
    let idx_chars: Vec<char> = "691082374".chars().collect();
    let sbox_idx = idx_chars[((user_id % 100).unsigned_abs() as usize) % 9];
    let sbox: Vec<char> = sbox_for(sbox_idx).unwrap().chars().collect();
    let (pleft, pright) = paddings_for(sbox_idx);

    let mut inner = String::new();
    inner.push(sbox_idx);
    for d in base9(user_id).chars() {
        let idx = d.to_digit(10).unwrap() as usize;
        inner.push(sbox[idx]);
    }
    let plen = 10isize - inner.len() as isize;
    if plen > 0 {
        let right = (plen + if plen <= 2 { 1 } else { 0 } - 1) / 2;
        let left_start = (pleft.len() as isize + right - plen) as usize;
        format!("{}{inner}{}", &pleft[left_start..], &pright[..right as usize])
    } else {
        inner
    }
}

pub fn unhash_id(hashed_id: &str) -> Option<i64> {
    if hashed_id.len() < 10 {
        return None;
    }
    let parts: Vec<&str> = hashed_id.split('5').collect();
    if parts.len() > 3 {
        return None;
    }
    let core = if parts.len() > 1 { parts[1] } else { parts[0] };
    let mut chars = core.chars();
    let idx = chars.next()?;
    let sbox = sbox_for(idx)?;
    let mut val: i64 = 0;
    for c in chars {
        let pos = sbox.find(c)? as i64;
        val = val * 9 + pos;
    }
    if hash_id(val) == hashed_id {
        Some(val)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_user_ids() {
        for uid in [1, 2, 100, 12345, 100001, 9999999] {
            let h = hash_id(uid);
            assert!(h.len() >= 10, "hash {h} too short");
            assert_eq!(unhash_id(&h), Some(uid));
        }
    }
}
