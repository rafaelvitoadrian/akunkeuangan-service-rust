//! Audit — output JSON kompatibel Gson untuk `/event/events` dan `/event/evententries`.
//!
//! Gson semantics (berbeda dari Jackson!):
//! - dateFormat "yyyy-MM-dd'T'HH:mm:ssXXX" (offset zona sistem, "Z" untuk UTC)
//! - field null TIDAK ditulis; angka primitif yang NULL di database menjadi 0
//! - disableHtmlEscaping
//! - `data` getter mengembalikan hasil dekompresi bila compressedData terisi
//! - byte[] (compressedData) → Gson menulis ARRAY ANGKA (bukan Base64)
//!
//! Urutan field direkam dari EventEntry.java:
//! entryId, eventId, name, timeStamp, nanoSecondsOnTimestamp, businessIdentifier,
//! data, compressedData, entityName, entityId, masterId, revisionId

use anyhow::Result;
use serde_json::{json, Value};

/// Bangun satu objek EventEntry dalam bentuk Gson.
#[allow(clippy::too_many_arguments)]
pub fn entry_json(
    entry_id: i64,
    event_id: &str,
    name: Option<String>,
    time_stamp: Option<String>,
    nano_seconds: Option<i32>,
    business_identifier: Option<String>,
    data: Option<String>,
    compressed_data: Option<Vec<u8>>,
    entity_name: Option<String>,
    entity_id: Option<i64>,
    master_id: Option<i64>,
    revision_id: Option<i64>,
) -> Result<Value> {
    // data: getter mengembalikan decompressed bila compressedData terisi
    let data = data.or_else(|| {
        compressed_data
            .as_ref()
            .and_then(|c| inflate(c).ok())
            .and_then(|b| String::from_utf8(b).ok())
    });
    // Gson menulis byte[] sebagai array angka (byte Java bertanda)
    let compressed: Option<Vec<i8>> = compressed_data.map(|v| v.into_iter().map(|b| b as i8).collect());
    Ok(without_nulls(json!({
        "entryId": entry_id,
        "eventId": event_id,
        "name": name,
        "timeStamp": time_stamp.map(fmt_gson_offset),
        "nanoSecondsOnTimestamp": nano_seconds.unwrap_or(0),
        "businessIdentifier": business_identifier,
        "data": data,
        "compressedData": compressed,
        "entityName": entity_name,
        "entityId": entity_id.unwrap_or(0),
        "masterId": master_id.unwrap_or(0),
        "revisionId": revision_id.unwrap_or(0),
    })))
}

/// Bangun satu objek AuditEvent dalam bentuk Gson.
#[allow(clippy::too_many_arguments)]
pub fn event_json(
    id: Option<String>,
    name: Option<String>,
    event_type: Option<String>,
    parent_id: Option<String>,
    user_name: Option<String>,
    participant_main_id: Option<String>,
    time_stamp: Option<String>,
    nano_seconds: Option<i32>,
    remote_host: Option<String>,
) -> Value {
    without_nulls(json!({
        "id": id,
        "name": name,
        "type": event_type,
        "parentId": parent_id,
        "userName": user_name,
        "participantMainId": participant_main_id,
        "timeStamp": time_stamp.map(fmt_gson_offset),
        "nanoSecondsOnTimestamp": nano_seconds.unwrap_or(0),
        "remoteHost": remote_host,
    }))
}

fn without_nulls(mut value: Value) -> Value {
    if let Value::Object(map) = &mut value {
        map.retain(|_, v| !v.is_null());
    }
    value
}

/// Nilai "YYYY-MM-DD HH24:MI:SS[.FF6]" dari TO_CHAR → "yyyy-MM-dd'T'HH:mm:ssXXX".
fn fmt_gson_offset(v: String) -> String {
    v.split('.').next().unwrap_or(&v).replace(' ', "T") + &offset()
}

/// Offset zona aplikasi (`APP_UTC_OFFSET_MINUTES`) menurut pola Java XXX.
pub fn offset() -> String {
    let minutes = std::env::var("APP_UTC_OFFSET_MINUTES").ok()
        .and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
    fmt_offset(minutes)
}
fn fmt_offset(minutes: i32) -> String {
    if minutes == 0 { return "Z".into(); }
    let sign = if minutes < 0 { '-' } else { '+' };
    format!("{sign}{:02}:{:02}", minutes.abs() / 60, minutes.abs() % 60)
}

/// CompressionUtil di kode lama memakai java.util.zip.DeflaterOutputStream,
/// yang menulis format zlib (dengan header), bukan DEFLATE mentah.
pub fn deflate(data: &[u8]) -> Result<Vec<u8>> {
    use std::io::Write;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data)?;
    Ok(encoder.finish()?)
}
fn inflate(data: &[u8]) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data).read_to_end(&mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_follow_gson() {
        let text = "x".repeat(100);
        let packed = deflate(text.as_bytes()).unwrap();
        assert_eq!(packed[0], 0x78, "zlib header, as written by java.util.zip");
        let entry = entry_json(1, "e", Some("CREATED".into()), None, None, None, None,
            Some(packed.clone()), None, Some(5), None, None).unwrap();
        assert_eq!(entry["data"], text);
        assert_eq!(entry["compressedData"][1], packed[1] as i8);
        assert_eq!(entry.as_object().unwrap().keys().collect::<Vec<_>>(), ["entryId", "eventId", "name",
            "nanoSecondsOnTimestamp", "data", "compressedData", "entityId", "masterId", "revisionId"]);
        assert_eq!(entry["masterId"], 0);
        assert_eq!([0, 420, -210].map(fmt_offset), ["Z", "+07:00", "-03:30"]);
    }
}
