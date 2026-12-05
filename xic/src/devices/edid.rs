//! Who a monitor says it is, from the first block of its EDID, named as
//! SPEC.md's monitors are: the maker by the list of PNP ids, the model by its
//! name or else its product code, the serial by its text or else its number.

use layout::MonitorId;

const HEADER: [u8; 8] = [0, 255, 255, 255, 255, 255, 255, 0];
/// The block's length, and where its four descriptors begin.
const BLOCK: usize = 128;
const DESCRIPTORS: [usize; 4] = [54, 72, 90, 108];
const SERIAL_TEXT: u8 = 0xff;
const NAME_TEXT: u8 = 0xfc;

/// The three letters of the maker.
fn maker(bytes: [u8; 2]) -> Option<String> {
    let packed = u16::from_be_bytes(bytes);
    let letter = |shift: u16| {
        let five = (packed >> shift & 0x1f) as u8;
        (1..=26)
            .contains(&five)
            .then(|| char::from(b'A' + five - 1))
    };
    Some([letter(10)?, letter(5)?, letter(0)?].iter().collect())
}

/// The text of the descriptor of this kind, if the block has one.
fn text(block: &[u8], kind: u8) -> Option<String> {
    let found = DESCRIPTORS.iter().find_map(|&at| {
        let d = block.get(at..at + 18)?;
        (d[..3] == [0, 0, 0] && d[3] == kind).then(|| &d[5..])
    })?;
    let end = found.iter().position(|&b| b == b'\n');
    let said = String::from_utf8_lossy(&found[..end.unwrap_or(found.len())]);
    let said = said.trim();
    (!said.is_empty()).then(|| said.to_owned())
}

/// The name `list` gives the maker of this PNP id: lines of an id, a tab and
/// a name.
fn named<'a>(list: &'a str, id: &str) -> Option<&'a str> {
    list.lines().find_map(|line| {
        let (found, name) = line.split_once('\t')?;
        (found == id).then(|| name.trim())
    })
}

/// The monitor `edid` describes, with makers named by `list` (`pnp.ids`);
/// `None` for what is no EDID.
pub fn identity(edid: &[u8], list: &str) -> Option<MonitorId> {
    let block = edid.get(..BLOCK)?;
    let sum = block.iter().fold(0_u8, |sum, &b| sum.wrapping_add(b));
    if block[..8] != HEADER || sum != 0 {
        return None;
    }
    let id = maker([block[8], block[9]])?;
    let make = named(list, &id).unwrap_or(&id).to_owned();
    let product = u16::from_le_bytes([block[10], block[11]]);
    let number = u32::from_le_bytes([block[12], block[13], block[14], block[15]]);
    let model = text(block, NAME_TEXT).unwrap_or_else(|| format!("0x{product:04X}"));
    let serial = text(block, SERIAL_TEXT).unwrap_or_else(|| format!("0x{number:08X}"));
    Some(MonitorId::new(&make, &model, &serial))
}

#[cfg(test)]
mod tests;
