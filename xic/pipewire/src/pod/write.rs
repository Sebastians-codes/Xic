//! Writing values.

use super::kind;

/// Values one after another.
#[derive(Clone, Debug, Default)]
pub struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    fn word(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_ne_bytes());
    }

    /// A value whose body `fill` writes, its size filled in after.
    fn value(&mut self, kind: u32, fill: impl FnOnce(&mut Self)) {
        let start = self.bytes.len();
        self.word(0);
        self.word(kind);
        fill(self);
        let size = self.bytes.len() - start - 8;
        self.bytes[start..start + 4].copy_from_slice(&(size as u32).to_ne_bytes());
        self.bytes.resize(start + 8 + super::padded(size), 0);
    }

    pub fn none(&mut self) {
        self.value(kind::NONE, |_| {});
    }

    pub fn boolean(&mut self, value: bool) {
        self.value(kind::BOOL, |w| w.word(value.into()));
    }

    pub fn id(&mut self, value: u32) {
        self.value(kind::ID, |w| w.word(value));
    }

    pub fn int(&mut self, value: i32) {
        self.value(kind::INT, |w| w.word(value as u32));
    }

    pub fn long(&mut self, value: i64) {
        self.value(kind::LONG, |w| {
            w.bytes.extend_from_slice(&value.to_ne_bytes());
        });
    }

    pub fn float(&mut self, value: f32) {
        self.value(kind::FLOAT, |w| w.word(value.to_bits()));
    }

    /// Text up to its first zero byte, which would end it for the reader.
    pub fn string(&mut self, value: &str) {
        let text = value.split('\0').next().unwrap_or("");
        self.value(kind::STRING, |w| {
            w.bytes.extend_from_slice(text.as_bytes());
            w.bytes.push(0);
        });
    }

    pub fn rectangle(&mut self, width: u32, height: u32) {
        self.value(kind::RECTANGLE, |w| {
            w.word(width);
            w.word(height);
        });
    }

    pub fn fraction(&mut self, over: u32, under: u32) {
        self.value(kind::FRACTION, |w| {
            w.word(over);
            w.word(under);
        });
    }

    /// The descriptor sent at `index` with the message; -1 for none.
    pub fn descriptor(&mut self, index: i64) {
        self.value(kind::FD, |w| {
            w.bytes.extend_from_slice(&index.to_ne_bytes());
        });
    }

    pub fn structure(&mut self, fill: impl FnOnce(&mut Self)) {
        self.value(kind::STRUCT, fill);
    }

    /// An object of type `of`, for the parameter `id`; its properties are
    /// written with [`Writer::property`].
    pub fn object(&mut self, of: u32, id: u32, fill: impl FnOnce(&mut Self)) {
        self.value(kind::OBJECT, |w| {
            w.word(of);
            w.word(id);
            fill(w);
        });
    }

    /// The head of a property: its one value is written next.
    pub fn property(&mut self, key: u32, flags: u32) {
        self.word(key);
        self.word(flags);
    }

    /// A choice `how` among `values`, each of `size` bytes and type `of`.
    fn choice(&mut self, how: u32, of: u32, size: u32, values: impl FnOnce(&mut Self)) {
        self.value(kind::CHOICE, |w| {
            w.word(how);
            w.word(0);
            w.word(size);
            w.word(of);
            values(w);
        });
    }

    pub fn choice_int(&mut self, how: u32, values: &[i32]) {
        self.choice(how, kind::INT, 4, |w| {
            values.iter().for_each(|&v| w.word(v as u32));
        });
    }

    pub fn choice_long(&mut self, how: u32, values: &[i64]) {
        self.choice(how, kind::LONG, 8, |w| {
            for value in values {
                w.bytes.extend_from_slice(&value.to_ne_bytes());
            }
        });
    }

    pub fn choice_fraction(&mut self, how: u32, values: &[(u32, u32)]) {
        self.choice(how, kind::FRACTION, 8, |w| {
            for &(over, under) in values {
                w.word(over);
                w.word(under);
            }
        });
    }

    /// An object read elsewhere, as the parameter `id`.
    pub fn object_as(&mut self, object: &super::Object<'_>, id: u32) {
        self.object(object.of, id, |w| {
            w.bytes.extend_from_slice(object.properties())
        });
    }

    /// Values already written, as they are.
    pub fn raw(&mut self, values: &[u8]) {
        debug_assert!(values.len().is_multiple_of(8));
        self.bytes.extend_from_slice(values);
    }
}
