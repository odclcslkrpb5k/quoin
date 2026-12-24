//! D-Bus messages as bytes.

use crate::value::{Reader, Type, Value, Writer, signature_of};

/// The largest message that is read. The specification allows 128 MiB; all drives of a machine take
/// some 100 KiB.
pub const MESSAGE_MAX: usize = 4 << 20;
/// The part whose length is always the same.
const START: usize = 16;
/// "Ask the user for the administrator's password if need be."
const MAY_ASK: u8 = 4;

/// What a message is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Call,
    /// The answer to the call with this number.
    Answer(u32),
    /// The answer to the call with this number, which failed. The error's name.
    Error(u32, String),
    Signal,
}

/// A message.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub kind: MessageKind,
    pub serial: u32,
    pub path: String,
    pub interface: String,
    /// The method's or signal's name.
    pub member: String,
    /// Whom it is for. Empty for a signal to all.
    pub destination: String,
    /// The bus writes this, so it is true.
    pub sender: String,
    pub body: Vec<Value>,
}

/// Bytes that hold a message, or not yet.
#[derive(Clone, Debug, PartialEq)]
pub enum Sent {
    /// It, and the bytes that it took. None for one of a kind that is to be passed over.
    Whole(Option<Message>, usize),
    Incomplete,
    /// This is no D-Bus, or larger than allowed: nothing after it makes sense.
    Broken,
}

impl Message {
    /// Its bytes.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut body = Writer::default();
        body.put_all(&self.body);
        let mut fields = Vec::new();
        let mut field = |code: u8, value: Value| {
            fields.push(Value::Struct(vec![Value::Byte(code), value.variant()]));
        };
        let (kind, flags) = match &self.kind {
            MessageKind::Call => (1, MAY_ASK),
            MessageKind::Answer(to) => {
                field(5, Value::U32(*to));
                (2, 0)
            }
            MessageKind::Error(to, name) => {
                field(5, Value::U32(*to));
                field(4, Value::text(name));
                (3, 0)
            }
            MessageKind::Signal => (4, 0),
        };
        if !self.path.is_empty() {
            field(1, Value::Path(self.path.clone()));
        }
        for (code, text) in
            [(2, &self.interface), (3, &self.member), (6, &self.destination), (7, &self.sender)]
        {
            if !text.is_empty() {
                field(code, Value::text(text));
            }
        }
        if !self.body.is_empty() {
            field(8, Value::Signature(signature_of(&self.body)));
        }
        let mut out = Writer::default();
        let length = u32::try_from(body.out.len()).unwrap_or(u32::MAX);
        let start = [b'l', kind, flags, 1].map(Value::Byte);
        out.put_all(&start);
        out.put(&Value::U32(length));
        out.put(&Value::U32(self.serial));
        out.put(&Value::Array(Type::Struct(vec![Type::Byte, Type::Variant]).into(), fields));
        out.align(8);
        out.out.extend(body.out);
        out.out
    }

    /// Reads the message that `input` starts with.
    #[must_use]
    pub fn decode(input: &[u8]) -> Sent {
        let Some(start) = input.get(..START) else { return Sent::Incomplete };
        let Some(length) = whole_length(start) else { return Sent::Broken };
        let Some(whole) = input.get(..length) else { return Sent::Incomplete };
        read(whole).unwrap_or(Sent::Broken)
    }
}

fn is_big(start: &[u8]) -> Option<bool> {
    match start.first()? {
        b'l' => Some(false),
        b'B' => Some(true),
        _ => None,
    }
}

/// How long the message is that starts so. None if it isn't one, or too large.
fn whole_length(start: &[u8]) -> Option<usize> {
    let mut reader = Reader::new(start, is_big(start)?);
    let kinds = Type::parse_all("yyyyuuu")?;
    let values: Option<Vec<Value>> = kinds.iter().map(|kind| reader.get(kind, 0)).collect();
    let values = values?;
    let number = |at: usize| usize::try_from(values.get(at)?.as_number()?).ok();
    let (version, body, fields) = (number(3)?, number(4)?, number(6)?);
    let head = START.checked_add(fields)?.checked_next_multiple_of(8)?;
    let whole = head.checked_add(body)?;
    (version == 1 && whole <= MESSAGE_MAX).then_some(whole)
}

/// Reads a message whose length is known. None if it is malformed.
fn read(whole: &[u8]) -> Option<Sent> {
    let mut reader = Reader::new(whole, is_big(whole)?);
    let kinds = Type::parse_all("yyyyuua(yv)")?;
    let values: Option<Vec<Value>> = kinds.iter().map(|kind| reader.get(kind, 0)).collect();
    let values = values?;
    reader.align(8)?;
    let field = |code: u64| {
        let fields = values.last()?.parts().iter().map(Value::parts);
        let mut fields =
            fields.filter(|field| field.first().and_then(Value::as_number) == Some(code));
        let Value::Variant(value) = fields.next()?.get(1)? else { return None };
        Some(&**value)
    };
    // Each has the type that the specification says, or this is no message.
    let text = |code: u64| match (code, field(code)) {
        (_, None) => Some(String::new()),
        (1, Some(Value::Path(text)))
        | (2 | 3 | 4 | 6 | 7, Some(Value::Text(text)))
        | (8, Some(Value::Signature(text))) => Some(text.clone()),
        _ => None,
    };
    let answers = || if let Some(Value::U32(to)) = field(5) { Some(*to) } else { None };
    let mut body = Vec::new();
    for kind in Type::parse_all(&text(8)?)? {
        body.push(reader.get(&kind, 0)?);
    }
    if !reader.is_at_end() || reader.at() != whole.len() {
        return None;
    }
    let kind = match values.get(1)?.as_number()? {
        1 => MessageKind::Call,
        2 => MessageKind::Answer(answers()?),
        3 => MessageKind::Error(answers()?, text(4)?),
        4 => MessageKind::Signal,
        0 => return None,
        // One that doesn't exist yet.
        _ => return Some(Sent::Whole(None, whole.len())),
    };
    let message = Message {
        kind,
        serial: u32::try_from(values.get(5)?.as_number()?).ok()?,
        path: text(1)?,
        interface: text(2)?,
        member: text(3)?,
        destination: text(6)?,
        sender: text(7)?,
        body,
    };
    Some(Sent::Whole(Some(message), whole.len()))
}
