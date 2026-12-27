use super::value_bridge::{js_err, js_value_to_bytes};
use rquickjs::{
    function::Func, Array, Ctx, Object, Result as JsResult, TypedArray, Value as JsValue,
};
use std::collections::BTreeMap;

/// JS safe integer upper bound (`2^53 - 1`) to avoid silent IEEE-754 precision loss.
const MAX_JS_SAFE_INT: u64 = 9_007_199_254_740_991;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtoFieldValue {
    Varint(u64),
    Fixed64([u8; 8]),
    LengthDelimited(Vec<u8>),
    Fixed32([u8; 4]),
}

/// Pure Rust Protobuf wire-format decoder.
///
/// Maps field numbers to raw wire-typed values without assigning domain semantics.
/// Supports wire types: 0 (varint), 1 (64-bit), 2 (length-delimited), 5 (32-bit).
pub fn decode_proto_wire(bytes: &[u8]) -> Result<BTreeMap<u32, Vec<ProtoFieldValue>>, String> {
    let mut out: BTreeMap<u32, Vec<ProtoFieldValue>> = BTreeMap::new();
    let mut pos = 0usize;

    while pos < bytes.len() {
        let tag = read_varint(bytes, &mut pos)?;
        let field_num_u64 = tag >> 3;
        if field_num_u64 == 0 || field_num_u64 > u32::MAX as u64 {
            return Err(format!("invalid protobuf field number: {field_num_u64}"));
        }
        let field_num = field_num_u64 as u32;
        let wire_type = tag & 0x07;

        let value = match wire_type {
            0 => ProtoFieldValue::Varint(read_varint(bytes, &mut pos)?),
            1 => {
                let end = pos
                    .checked_add(8)
                    .filter(|&e| e <= bytes.len())
                    .ok_or_else(|| "truncated protobuf fixed64 field".to_string())?;
                let mut raw = [0u8; 8];
                raw.copy_from_slice(&bytes[pos..end]);
                pos = end;
                ProtoFieldValue::Fixed64(raw)
            }
            2 => {
                let len_u64 = read_varint(bytes, &mut pos)?;
                let len = usize::try_from(len_u64)
                    .map_err(|_| "protobuf length-delimited field exceeds usize".to_string())?;
                let end = pos
                    .checked_add(len)
                    .filter(|&e| e <= bytes.len())
                    .ok_or_else(|| "truncated protobuf length-delimited field".to_string())?;
                let payload = bytes[pos..end].to_vec();
                pos = end;
                ProtoFieldValue::LengthDelimited(payload)
            }
            5 => {
                let end = pos
                    .checked_add(4)
                    .filter(|&e| e <= bytes.len())
                    .ok_or_else(|| "truncated protobuf fixed32 field".to_string())?;
                let mut raw = [0u8; 4];
                raw.copy_from_slice(&bytes[pos..end]);
                pos = end;
                ProtoFieldValue::Fixed32(raw)
            }
            other => {
                return Err(format!(
                    "unsupported protobuf wire type {other} for field {field_num}"
                ));
            }
        };

        out.entry(field_num).or_default().push(value);
    }

    Ok(out)
}

fn read_varint(bytes: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut result = 0u64;
    let mut shift = 0u32;

    loop {
        let byte = *bytes
            .get(*pos)
            .ok_or_else(|| "truncated protobuf varint".to_string())?;
        *pos += 1;

        let low = (byte & 0x7f) as u64;
        if shift == 63 && low > 1 {
            return Err("protobuf varint overflow".to_string());
        }
        result |= low << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift >= 70 {
            return Err("protobuf varint exceeds 10 bytes".to_string());
        }
    }
}

fn u64_to_js_safe<'js>(ctx: &Ctx<'js>, value: u64) -> JsResult<JsValue<'js>> {
    if value <= MAX_JS_SAFE_INT {
        Ok(JsValue::new_float(ctx.clone(), value as f64))
    } else {
        Ok(rquickjs::String::from_str(ctx.clone(), &value.to_string())?.into_value())
    }
}

pub(super) fn build_host_proto<'js>(ctx: &Ctx<'js>) -> JsResult<Object<'js>> {
    let proto = Object::new(ctx.clone())?;
    proto.set(
        "decode",
        Func::from(
            |ctx: Ctx<'js>, input: JsValue<'js>| -> JsResult<Object<'js>> {
                let bytes = js_value_to_bytes(&ctx, input)?;
                let fields = decode_proto_wire(&bytes).map_err(|err| js_err(&ctx, err))?;
                let result = Object::new(ctx.clone())?;
                for (field_num, entries) in fields {
                    let arr = Array::new(ctx.clone())?;
                    for (idx, entry) in entries.into_iter().enumerate() {
                        let obj = Object::new(ctx.clone())?;
                        match entry {
                            ProtoFieldValue::Varint(val) => {
                                obj.set("type", 0)?;
                                obj.set("val", u64_to_js_safe(&ctx, val)?)?;
                            }
                            ProtoFieldValue::Fixed64(raw) => {
                                obj.set("type", 1)?;
                                obj.set("val", u64_to_js_safe(&ctx, u64::from_le_bytes(raw))?)?;
                                obj.set("bytes", TypedArray::<u8>::new_copy(ctx.clone(), raw)?)?;
                            }
                            ProtoFieldValue::LengthDelimited(data) => {
                                obj.set("type", 2)?;
                                obj.set("bytes", TypedArray::<u8>::new_copy(ctx.clone(), data)?)?;
                            }
                            ProtoFieldValue::Fixed32(raw) => {
                                obj.set("type", 5)?;
                                obj.set("val", u32::from_le_bytes(raw) as f64)?;
                                obj.set("bytes", TypedArray::<u8>::new_copy(ctx.clone(), raw)?)?;
                            }
                        }
                        arr.set(idx, obj)?;
                    }
                    result.set(field_num.to_string().as_str(), arr)?;
                }
                Ok(result)
            },
        ),
    )?;
    Ok(proto)
}
