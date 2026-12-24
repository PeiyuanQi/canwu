//! Reads a continuation checkpoint from its JSON, watching a cancel
//! (gap G-148).
//!
//! The wire contract refuses a field the types do not declare, which decoding
//! alone drops silently. The general path (`deserialize_current_json`) finds
//! such a field by parsing the text to a value tree, decoding the type from
//! the tree, and walking the type's encoding against it. For a checkpoint of
//! 200 MB the tree is most of the time and of the memory.
//!
//! A checkpoint a host stored is the text `ContinuationCheckpoint::to_json`
//! wrote, and encoding what it decodes to gives that text back. So
//! [`decode`] first decodes the type straight from the text, then encodes it
//! again and compares the encoding with the text as it is written. When every
//! byte is the same, the text holds nothing the type dropped, and the general
//! path would accept it with the same value: both read the same document, and
//! the walk compares it with itself.
//!
//! Any other outcome (a difference, a decode error, text left over) decides
//! nothing. The general path then runs in full, so pretty-printed or reordered
//! input still restores, and every refusal keeps its code and its message.
//!
//! [`Watched`] is how the decode can stop: it wraps the deserializer, and
//! everything the deserializer lends out, and forwards every call unchanged.
//! Before each element, key, and value it checks the token.

use super::restore_cancel::RestoreCancel;
use super::{CanwuError, restore_stages};
use serde::de::{
    self, DeserializeSeed, Deserializer, EnumAccess, MapAccess, SeqAccess, VariantAccess, Visitor,
};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io;

/// Bytes of the encoding compared between two checks of the token.
const BYTES_PER_CHECK: usize = 64 * 1_024;

/// Decodes `json`, refusing unknown fields and noncanonical encodings exactly
/// as `deserialize_current_json` does.
///
/// The first path checks `cancel` throughout. The general path checks it only
/// between its steps, each of which takes seconds on a large document.
pub(super) fn decode<T>(
    json: &str,
    label: &str,
    cancel: &RestoreCancel<'_>,
) -> Result<T, CanwuError>
where
    T: for<'de> Deserialize<'de> + Serialize,
{
    cancel.check()?;
    if let Some(decoded) = decode_own_encoding(json, cancel) {
        return Ok(decoded);
    }
    // A stop inside the first path needs no further check, whose mark would
    // count the freeing of what was decoded as work.
    cancel.settle(Ok(()))?;
    cancel.check()?;
    super::deserialize_current_json_watched(json, label, cancel)
}

/// The value of `json` when `json` is exactly the encoding of that value.
/// `None` means only that this path cannot tell, or that `cancel` stopped it.
pub(super) fn decode_own_encoding<T>(json: &str, cancel: &RestoreCancel<'_>) -> Option<T>
where
    T: for<'de> Deserialize<'de> + Serialize,
{
    let mut deserializer = serde_json::Deserializer::from_str(json);
    let decoded = T::deserialize(Watched {
        inner: &mut deserializer,
        cancel,
    })
    .and_then(|decoded| deserializer.end().map(|()| decoded));
    restore_stages::ended("json: decode the type from the text");
    let decoded = decoded.ok()?;
    let same = is_encoding_of(json, &decoded, cancel);
    restore_stages::ended("json: compare its encoding with the text");
    same.then_some(decoded)
}

/// Whether the encoding of `value` is `json`, byte for byte.
fn is_encoding_of<T: Serialize>(json: &str, value: &T, cancel: &RestoreCancel<'_>) -> bool {
    let mut text = SameText {
        rest: json.as_bytes(),
        until_check: 0,
        cancel,
    };
    serde_json::to_writer(&mut text, value).is_ok() && text.rest.is_empty()
}

/// Accepts exactly the bytes of `rest`, in order.
struct SameText<'a> {
    rest: &'a [u8],
    until_check: usize,
    cancel: &'a RestoreCancel<'a>,
}

impl io::Write for SameText<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let Some((text, rest)) = self.rest.split_at_checked(bytes.len()) else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        if text != bytes {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.rest = rest;
        if bytes.len() < self.until_check {
            self.until_check -= bytes.len();
        } else {
            if self.cancel.asked() {
                return Err(io::ErrorKind::Other.into());
            }
            self.until_check = BYTES_PER_CHECK;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A deserializer, visitor, access, or seed that forwards every call to
/// `inner` and hands on what it receives wrapped the same way. Scalars, map
/// keys, and variant names go through unwrapped: nothing long lies below
/// them.
struct Watched<'a, T> {
    inner: T,
    cancel: &'a RestoreCancel<'a>,
}

impl<'a, T> Watched<'a, T> {
    /// `inner` under the same token.
    const fn also<U>(&self, inner: U) -> Watched<'a, U> {
        Watched {
            inner,
            cancel: self.cancel,
        }
    }

    /// The error only stops the decode; the caller of [`decode`] reads the
    /// token, not the message.
    fn check<E: de::Error>(&self) -> Result<(), E> {
        if self.cancel.asked() {
            Err(E::custom("the restore was cancelled"))
        } else {
            Ok(())
        }
    }
}

macro_rules! deserialize_scalars {
    ($($method:ident)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            self.inner.$method(visitor)
        }
    )*};
}

macro_rules! deserialize_containers {
    ($($method:ident($($argument:ident: $type:ty),*))*) => {$(
        fn $method<V: Visitor<'de>>(
            self,
            $($argument: $type,)*
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            let visitor = self.also(visitor);
            self.inner.$method($($argument,)* visitor)
        }
    )*};
}

impl<'de, D: Deserializer<'de>> Deserializer<'de> for Watched<'_, D> {
    type Error = D::Error;

    deserialize_scalars! {
        deserialize_bool
        deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64 deserialize_i128
        deserialize_u8 deserialize_u16 deserialize_u32 deserialize_u64 deserialize_u128
        deserialize_f32 deserialize_f64
        deserialize_char deserialize_str deserialize_string
        deserialize_bytes deserialize_byte_buf
        deserialize_unit deserialize_identifier deserialize_ignored_any
    }

    deserialize_containers! {
        deserialize_any()
        deserialize_option()
        deserialize_newtype_struct(name: &'static str)
        deserialize_seq()
        deserialize_tuple(len: usize)
        deserialize_tuple_struct(name: &'static str, len: usize)
        deserialize_map()
        deserialize_struct(name: &'static str, fields: &'static [&'static str])
        deserialize_enum(name: &'static str, variants: &'static [&'static str])
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.inner.deserialize_unit_struct(name, visitor)
    }

    fn is_human_readable(&self) -> bool {
        self.inner.is_human_readable()
    }
}

macro_rules! visit_scalars {
    ($($method:ident: $type:ty,)*) => {$(
        fn $method<E: de::Error>(self, value: $type) -> Result<Self::Value, E> {
            self.inner.$method(value)
        }
    )*};
}

impl<'de, V: Visitor<'de>> Visitor<'de> for Watched<'_, V> {
    type Value = V::Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.expecting(formatter)
    }

    visit_scalars! {
        visit_bool: bool,
        visit_i8: i8,
        visit_i16: i16,
        visit_i32: i32,
        visit_i64: i64,
        visit_i128: i128,
        visit_u8: u8,
        visit_u16: u16,
        visit_u32: u32,
        visit_u64: u64,
        visit_u128: u128,
        visit_f32: f32,
        visit_f64: f64,
        visit_char: char,
        visit_str: &str,
        visit_borrowed_str: &'de str,
        visit_string: String,
        visit_bytes: &[u8],
        visit_borrowed_bytes: &'de [u8],
        visit_byte_buf: Vec<u8>,
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        self.inner.visit_none()
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        self.inner.visit_unit()
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        let deserializer = self.also(deserializer);
        self.inner.visit_some(deserializer)
    }

    fn visit_newtype_struct<D: Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        let deserializer = self.also(deserializer);
        self.inner.visit_newtype_struct(deserializer)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, elements: A) -> Result<Self::Value, A::Error> {
        let elements = self.also(elements);
        self.inner.visit_seq(elements)
    }

    fn visit_map<A: MapAccess<'de>>(self, entries: A) -> Result<Self::Value, A::Error> {
        let entries = self.also(entries);
        self.inner.visit_map(entries)
    }

    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
        let data = self.also(data);
        self.inner.visit_enum(data)
    }
}

impl<'de, S: DeserializeSeed<'de>> DeserializeSeed<'de> for Watched<'_, S> {
    type Value = S::Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<S::Value, D::Error> {
        let deserializer = self.also(deserializer);
        self.inner.deserialize(deserializer)
    }
}

impl<'de, A: SeqAccess<'de>> SeqAccess<'de> for Watched<'_, A> {
    type Error = A::Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Self::Error> {
        self.check::<A::Error>()?;
        let seed = self.also(seed);
        self.inner.next_element_seed(seed)
    }

    fn size_hint(&self) -> Option<usize> {
        self.inner.size_hint()
    }
}

impl<'de, A: MapAccess<'de>> MapAccess<'de> for Watched<'_, A> {
    type Error = A::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Self::Error> {
        self.check::<A::Error>()?;
        self.inner.next_key_seed(seed)
    }

    fn next_value_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<T::Value, Self::Error> {
        self.check::<A::Error>()?;
        let seed = self.also(seed);
        self.inner.next_value_seed(seed)
    }

    fn size_hint(&self) -> Option<usize> {
        self.inner.size_hint()
    }
}

impl<'de, 'a, A: EnumAccess<'de>> EnumAccess<'de> for Watched<'a, A> {
    type Error = A::Error;
    type Variant = Watched<'a, A::Variant>;

    fn variant_seed<S: DeserializeSeed<'de>>(
        self,
        seed: S,
    ) -> Result<(S::Value, Self::Variant), Self::Error> {
        let cancel = self.cancel;
        let (name, variant) = self.inner.variant_seed(seed)?;
        Ok((
            name,
            Watched {
                inner: variant,
                cancel,
            },
        ))
    }
}

impl<'de, A: VariantAccess<'de>> VariantAccess<'de> for Watched<'_, A> {
    type Error = A::Error;

    fn unit_variant(self) -> Result<(), Self::Error> {
        self.inner.unit_variant()
    }

    fn newtype_variant_seed<S: DeserializeSeed<'de>>(
        self,
        seed: S,
    ) -> Result<S::Value, Self::Error> {
        let seed = self.also(seed);
        self.inner.newtype_variant_seed(seed)
    }

    fn tuple_variant<V: Visitor<'de>>(
        self,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        let visitor = self.also(visitor);
        self.inner.tuple_variant(len, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        let visitor = self.also(visitor);
        self.inner.struct_variant(fields, visitor)
    }
}
