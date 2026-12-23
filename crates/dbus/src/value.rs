//! D-Bus values, their types, and both as bytes.

use std::sync::Arc;

/// How deep a type or a value may go: the specification's limit for arrays and structs together.
const DEPTH_MAX: u32 = 64;
/// The specification's limit for a signature.
const SIGNATURE_MAX: usize = 255;

/// What a value is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    Byte,
    Bool,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    Double,
    Text,
    Path,
    Signature,
    /// A file that came beside the message. Quoin asks for none.
    File,
    Variant,
    Array(Arc<Type>),
    Struct(Vec<Type>),
    /// In an array only: a dictionary's entry.
    Entry(Box<Type>, Box<Type>),
}

/// One value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Byte(u8),
    Bool(bool),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    Double(f64),
    Text(String),
    Path(String),
    Signature(String),
    File(u32),
    Variant(Box<Value>),
    /// An array of bytes.
    Bytes(Vec<u8>),
    /// Any other array, with what is in it.
    /// The type is shared: a stranger's message may have very many arrays of a long one.
    Array(Arc<Type>, Vec<Value>),
    Struct(Vec<Value>),
    Entry(Box<Value>, Box<Value>),
}

impl Type {
    /// Reads the types that a signature names, such as `a{sv}u`.
    #[must_use]
    pub fn parse_all(signature: &str) -> Option<Vec<Self>> {
        if signature.len() > SIGNATURE_MAX {
            return None;
        }
        let mut letters = signature.chars();
        let mut all = Vec::new();
        while !letters.as_str().is_empty() {
            all.push(Self::parse(&mut letters, 0)?);
        }
        Some(all)
    }

    fn parse(letters: &mut std::str::Chars<'_>, depth: u32) -> Option<Self> {
        if depth > DEPTH_MAX {
            return None;
        }
        let deeper = depth.saturating_add(1);
        Some(match letters.next()? {
            'y' => Self::Byte,
            'b' => Self::Bool,
            'n' => Self::I16,
            'q' => Self::U16,
            'i' => Self::I32,
            'u' => Self::U32,
            'x' => Self::I64,
            't' => Self::U64,
            'd' => Self::Double,
            's' => Self::Text,
            'o' => Self::Path,
            'g' => Self::Signature,
            'h' => Self::File,
            'v' => Self::Variant,
            'a' if letters.as_str().starts_with('{') => {
                letters.next();
                let key = Self::parse(letters, deeper)?;
                let value = Self::parse(letters, deeper)?;
                if !key.is_basic() || letters.next() != Some('}') {
                    return None;
                }
                Self::Array(Arc::new(Self::Entry(Box::new(key), Box::new(value))))
            }
            'a' => Self::Array(Arc::new(Self::parse(letters, deeper)?)),
            '(' => {
                let mut parts = Vec::new();
                while !letters.as_str().starts_with(')') {
                    parts.push(Self::parse(letters, deeper)?);
                }
                letters.next();
                // An empty one would take no room, so there could be any number of them.
                if parts.is_empty() {
                    return None;
                }
                Self::Struct(parts)
            }
            _ => return None,
        })
    }

    fn is_basic(&self) -> bool {
        !matches!(self, Self::Variant | Self::Array(_) | Self::Struct(_) | Self::Entry(..))
    }

    fn write(&self, out: &mut String) {
        let letter = match self {
            Self::Byte => 'y',
            Self::Bool => 'b',
            Self::I16 => 'n',
            Self::U16 => 'q',
            Self::I32 => 'i',
            Self::U32 => 'u',
            Self::I64 => 'x',
            Self::U64 => 't',
            Self::Double => 'd',
            Self::Text => 's',
            Self::Path => 'o',
            Self::Signature => 'g',
            Self::File => 'h',
            Self::Variant => 'v',
            Self::Array(of) => {
                out.push('a');
                return of.write(out);
            }
            Self::Struct(parts) => {
                out.push('(');
                for part in parts {
                    part.write(out);
                }
                return out.push(')');
            }
            Self::Entry(key, value) => {
                out.push('{');
                key.write(out);
                value.write(out);
                return out.push('}');
            }
        };
        out.push(letter);
    }

    /// Where such a value may start: at a multiple of this.
    fn alignment(&self) -> usize {
        match self {
            Self::Byte | Self::Signature | Self::Variant => 1,
            Self::I16 | Self::U16 => 2,
            Self::Bool
            | Self::I32
            | Self::U32
            | Self::File
            | Self::Text
            | Self::Path
            | Self::Array(_) => 4,
            Self::I64 | Self::U64 | Self::Double | Self::Struct(_) | Self::Entry(..) => 8,
        }
    }
}

impl Value {
    /// A text in a variant and the like: what most options are.
    #[must_use]
    pub fn variant(self) -> Self {
        Self::Variant(Box::new(self))
    }

    #[must_use]
    pub fn text(text: &str) -> Self {
        Self::Text(text.to_owned())
    }

    /// A dictionary from names to variants: `a{sv}`.
    #[must_use]
    pub fn options<const N: usize>(all: [(&str, Self); N]) -> Self {
        let entry = |(name, value): (&str, Self)| {
            Self::Entry(Box::new(Self::text(name)), Box::new(value.variant()))
        };
        let of = Type::Entry(Box::new(Type::Text), Box::new(Type::Variant));
        Self::Array(Arc::new(of), all.into_iter().map(entry).collect())
    }

    fn kind(&self) -> Type {
        match self {
            Self::Byte(_) => Type::Byte,
            Self::Bool(_) => Type::Bool,
            Self::I16(_) => Type::I16,
            Self::U16(_) => Type::U16,
            Self::I32(_) => Type::I32,
            Self::U32(_) => Type::U32,
            Self::I64(_) => Type::I64,
            Self::U64(_) => Type::U64,
            Self::Double(_) => Type::Double,
            Self::Text(_) => Type::Text,
            Self::Path(_) => Type::Path,
            Self::Signature(_) => Type::Signature,
            Self::File(_) => Type::File,
            Self::Variant(_) => Type::Variant,
            Self::Bytes(_) => Type::Array(Arc::new(Type::Byte)),
            Self::Array(of, _) => Type::Array(Arc::clone(of)),
            Self::Struct(parts) => Type::Struct(parts.iter().map(Self::kind).collect()),
            Self::Entry(key, value) => Type::Entry(Box::new(key.kind()), Box::new(value.kind())),
        }
    }

    /// The value itself if this is a variant.
    #[must_use]
    pub fn inner(&self) -> &Self {
        let mut now = self;
        while let Self::Variant(value) = now {
            now = value;
        }
        now
    }

    /// A text, a path or a signature, in a variant or not.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        if let Self::Text(text) | Self::Path(text) | Self::Signature(text) = self.inner() {
            Some(text)
        } else {
            None
        }
    }

    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        if let Self::Bool(is) = self.inner() { Some(*is) } else { None }
    }

    /// Any whole number that isn't negative.
    #[must_use]
    pub fn as_number(&self) -> Option<u64> {
        // The other kinds aren't numbers, or have parts.
        #[expect(
            clippy::wildcard_enum_match_arm,
            reason = "what isn't a number, now or later, is none"
        )]
        match *self.inner() {
            Self::Byte(n) => Some(n.into()),
            Self::U16(n) => Some(n.into()),
            Self::U32(n) => Some(n.into()),
            Self::U64(n) => Some(n),
            Self::I16(n) => n.try_into().ok(),
            Self::I32(n) => n.try_into().ok(),
            Self::I64(n) => n.try_into().ok(),
            _ => None,
        }
    }

    /// What an array of bytes says, without the NUL that ends such a path.
    #[must_use]
    pub fn as_bytes(&self) -> Option<&[u8]> {
        if let Self::Bytes(bytes) = self.inner() {
            Some(bytes.strip_suffix(b"\0").unwrap_or(bytes))
        } else {
            None
        }
    }

    /// What is in an array or a struct. Nothing for anything else.
    #[must_use]
    pub fn parts(&self) -> &[Self] {
        if let Self::Array(_, parts) | Self::Struct(parts) = self.inner() { parts } else { &[] }
    }

    /// A dictionary's entries that have a text as their key.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &Self)> {
        self.parts().iter().filter_map(|part| {
            let Self::Entry(key, value) = part else { return None };
            Some((key.as_text()?, value.inner()))
        })
    }

    /// What a dictionary has under a name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Self> {
        self.entries().find(|(key, _)| *key == name).map(|(_, value)| value)
    }
}

/// The signature of these values.
pub(crate) fn signature_of(values: &[Value]) -> String {
    let mut out = String::new();
    for value in values {
        value.kind().write(&mut out);
    }
    out
}

/// Values as bytes, the lowest first.
#[derive(Debug, Default)]
pub(crate) struct Writer {
    pub(crate) out: Vec<u8>,
}

impl Writer {
    pub(crate) fn align(&mut self, to: usize) {
        self.out.resize(self.out.len().next_multiple_of(to), 0);
    }

    /// A length. None can be as long as 4 GiB: the message would be refused first.
    fn length(&mut self, length: usize) {
        self.out.extend(u32::try_from(length).unwrap_or(u32::MAX).to_le_bytes());
    }

    fn text(&mut self, text: &str) {
        self.length(text.len());
        self.out.extend(text.as_bytes());
        self.out.push(0);
    }

    fn signature(&mut self, text: &str) {
        self.out.push(u8::try_from(text.len()).unwrap_or(u8::MAX));
        self.out.extend(text.as_bytes());
        self.out.push(0);
    }

    pub(crate) fn put_all(&mut self, values: &[Value]) {
        for value in values {
            self.put(value);
        }
    }

    pub(crate) fn put(&mut self, value: &Value) {
        self.align(value.kind().alignment());
        match value {
            Value::Byte(n) => self.out.push(*n),
            Value::Bool(is) => self.out.extend(u32::from(*is).to_le_bytes()),
            Value::I16(n) => self.out.extend(n.to_le_bytes()),
            Value::U16(n) => self.out.extend(n.to_le_bytes()),
            Value::I32(n) => self.out.extend(n.to_le_bytes()),
            Value::U32(n) | Value::File(n) => self.out.extend(n.to_le_bytes()),
            Value::I64(n) => self.out.extend(n.to_le_bytes()),
            Value::U64(n) => self.out.extend(n.to_le_bytes()),
            Value::Double(n) => self.out.extend(n.to_le_bytes()),
            Value::Text(text) | Value::Path(text) => self.text(text),
            Value::Signature(text) => self.signature(text),
            Value::Variant(value) => {
                self.signature(&signature_of(std::slice::from_ref(value)));
                self.put(value);
            }
            Value::Bytes(bytes) => {
                self.length(bytes.len());
                self.out.extend(bytes);
            }
            Value::Array(of, parts) => {
                self.length(0);
                let length_end = self.out.len();
                self.align(of.alignment());
                let start = self.out.len();
                self.put_all(parts);
                // The bytes between the length and the first part don't count.
                let length = self.out.len().saturating_sub(start);
                let length = u32::try_from(length).unwrap_or(u32::MAX).to_le_bytes();
                let place = length_end.saturating_sub(length.len())..length_end;
                if let Some(place) = self.out.get_mut(place) {
                    place.copy_from_slice(&length);
                }
            }
            Value::Struct(parts) => self.put_all(parts),
            Value::Entry(key, value) => {
                self.put(key);
                self.put(value);
            }
        }
    }
}

/// Reads values from bytes. Positions count from the start of the message.
#[derive(Debug)]
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    is_big: bool,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(data: &'a [u8], is_big: bool) -> Self {
        Self { data, at: 0, is_big }
    }

    pub(crate) fn at(&self) -> usize {
        self.at
    }

    pub(crate) fn is_at_end(&self) -> bool {
        self.at == self.data.len()
    }

    pub(crate) fn align(&mut self, to: usize) -> Option<()> {
        let filler = self.at.checked_next_multiple_of(to)?.checked_sub(self.at)?;
        self.take(filler)?.iter().all(|&byte| byte == 0).then_some(())
    }

    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(length)?;
        let taken = self.data.get(self.at..end)?;
        self.at = end;
        Some(taken)
    }

    /// A number of `N` bytes, the lowest first.
    fn number<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.align(N)?;
        let mut bytes: [u8; N] = self.take(N)?.try_into().ok()?;
        if self.is_big {
            bytes.reverse();
        }
        Some(bytes)
    }

    pub(crate) fn u32(&mut self) -> Option<u32> {
        self.number().map(u32::from_le_bytes)
    }

    fn text(&mut self, length: usize) -> Option<String> {
        let text = str::from_utf8(self.take(length)?).ok()?;
        (self.take(1)? == b"\0" && !text.contains('\0')).then(|| text.to_owned())
    }

    fn length(&mut self) -> Option<usize> {
        self.u32()?.try_into().ok()
    }

    fn signature(&mut self) -> Option<String> {
        let length = self.take(1)?.first().copied()?;
        self.text(length.into())
    }

    /// A value of this type. None if there is no such value here.
    pub(crate) fn get(&mut self, kind: &Type, depth: u32) -> Option<Value> {
        if depth > DEPTH_MAX {
            return None;
        }
        let deeper = depth.saturating_add(1);
        self.align(kind.alignment())?;
        Some(match kind {
            Type::Byte => Value::Byte(self.take(1)?.first().copied()?),
            Type::Bool => match self.u32()? {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                _ => return None,
            },
            Type::I16 => Value::I16(i16::from_le_bytes(self.number()?)),
            Type::U16 => Value::U16(u16::from_le_bytes(self.number()?)),
            Type::I32 => Value::I32(i32::from_le_bytes(self.number()?)),
            Type::U32 => Value::U32(self.u32()?),
            Type::I64 => Value::I64(i64::from_le_bytes(self.number()?)),
            Type::U64 => Value::U64(u64::from_le_bytes(self.number()?)),
            Type::Double => Value::Double(f64::from_le_bytes(self.number()?)),
            Type::File => Value::File(self.u32()?),
            Type::Text => {
                let length = self.length()?;
                Value::Text(self.text(length)?)
            }
            Type::Path => {
                let length = self.length()?;
                let path = self.text(length)?;
                if !path.starts_with('/') {
                    return None;
                }
                Value::Path(path)
            }
            Type::Signature => {
                let signature = self.signature()?;
                Type::parse_all(&signature)?;
                Value::Signature(signature)
            }
            Type::Variant => {
                let mut kinds = Type::parse_all(&self.signature()?)?.into_iter();
                let (Some(kind), None) = (kinds.next(), kinds.next()) else { return None };
                self.get(&kind, deeper)?.variant()
            }
            Type::Array(of) => {
                let length = self.length()?;
                self.align(of.alignment())?;
                if **of == Type::Byte {
                    return Some(Value::Bytes(self.take(length)?.to_vec()));
                }
                let end = self.at.checked_add(length).filter(|&end| end <= self.data.len())?;
                let mut parts = Vec::new();
                while self.at < end {
                    parts.push(self.get(of, deeper)?);
                }
                if self.at != end {
                    return None;
                }
                Value::Array(Arc::clone(of), parts)
            }
            Type::Struct(of) => {
                let parts: Option<Vec<Value>> = of.iter().map(|of| self.get(of, deeper)).collect();
                Value::Struct(parts?)
            }
            Type::Entry(key, value) => {
                let key = self.get(key, deeper)?;
                Value::Entry(Box::new(key), Box::new(self.get(value, deeper)?))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_arrays_share_their_type() {
        // A thousand empty arrays: each a length, and what brings its first struct to 8 bytes.
        let mut data = 7996_u32.to_le_bytes().to_vec();
        data.resize(8000, 0);
        let of = Type::parse_all("aa(yy)").expect("a type");
        let value = Reader::new(&data, false).get(&of[0], 0).expect("a value");
        let Value::Array(of, parts) = value else { panic!("no array: {value:?}") };
        let Type::Array(inner) = &*of else { panic!("of something else: {of:?}") };
        assert_eq!(parts.len(), 1000);
        assert!(Arc::strong_count(inner) >= 1000);
    }
}
