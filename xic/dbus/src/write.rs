//! Marshalling values, little-endian. The caller keeps to the signature it
//! names; every value is padded to its alignment from the start of the body.

/// A body or header being written.
#[derive(Debug, Default)]
pub struct Writer {
    pub bytes: Vec<u8>,
}

impl Writer {
    pub fn pad(&mut self, to: usize) {
        let wanted = self.bytes.len().next_multiple_of(to);
        self.bytes.resize(wanted, 0);
    }

    pub fn byte(&mut self, value: u8) {
        self.bytes.push(value);
    }

    pub fn uint(&mut self, value: u32) {
        self.pad(4);
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub fn int(&mut self, value: i32) {
        self.uint(value.cast_unsigned());
    }

    pub fn double(&mut self, value: f64) {
        self.pad(8);
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub fn boolean(&mut self, value: bool) {
        self.uint(u32::from(value));
    }

    /// A string or object path.
    pub fn string(&mut self, value: &str) {
        self.uint(value.len() as u32);
        self.bytes.extend_from_slice(value.as_bytes());
        self.bytes.push(0);
    }

    pub fn signature(&mut self, value: &str) {
        self.byte(value.len() as u8);
        self.bytes.extend_from_slice(value.as_bytes());
        self.bytes.push(0);
    }

    /// The index of a descriptor among those sent with the message.
    pub fn descriptor(&mut self, index: u32) {
        self.uint(index);
    }

    /// A variant holding what `fill` writes, of the type `signature`.
    pub fn variant(&mut self, signature: &str, fill: impl FnOnce(&mut Self)) {
        self.signature(signature);
        fill(self);
    }

    /// An array whose elements are aligned to `element`, written by `fill`.
    pub fn array(&mut self, element: usize, fill: impl FnOnce(&mut Self)) {
        self.uint(0);
        let length_at = self.bytes.len() - 4;
        // Padding up to the first element does not count.
        self.pad(element);
        let start = self.bytes.len();
        fill(self);
        let length = (self.bytes.len() - start) as u32;
        self.bytes[length_at..length_at + 4].copy_from_slice(&length.to_le_bytes());
    }

    /// A struct or dictionary entry of what `fill` writes.
    pub fn structure(&mut self, fill: impl FnOnce(&mut Self)) {
        self.pad(8);
        fill(self);
    }
}
