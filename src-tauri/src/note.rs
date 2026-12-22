use crate::crypto::{open, seal, SecretKey};
use crate::sanitize::sanitize_html;
use serde::{Deserialize, Serialize};

pub const NOTE_MAGIC: &[u8; 4] = b"NSN1";
const NOTE_VERSION: u16 = 1;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    Verde,
    Amarelo,
    Vermelho,
    Azul,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Note {
    pub id: String,
    pub cor: Color,
    pub html: String,
    pub criada_em: i64,
    pub editada_em: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum NoteError {
    #[error("cabeçalho inválido")]
    BadHeader,
    #[error("versão não suportada")]
    UnsupportedVersion,
    #[error("falha ao decifrar")]
    Decrypt,
    #[error("JSON inválido")]
    Json,
    #[error("id inválido")]
    BadId,
}

pub fn new_note_id() -> String {
    let bytes: [u8; 16] = rand::random();
    hex::encode(bytes)
}

fn header() -> [u8; 6] {
    let mut h = [0u8; 6];
    h[..4].copy_from_slice(NOTE_MAGIC);
    h[4..].copy_from_slice(&NOTE_VERSION.to_le_bytes());
    h
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn encode_note(key: &SecretKey, note: &Note) -> Vec<u8> {
    let json = serde_json::to_vec(note).expect("serializar nota");
    let h = header();
    let mut out = h.to_vec();
    out.extend(seal(key, &h, &json));
    out
}

pub fn decode_note(key: &SecretKey, bytes: &[u8]) -> Result<Note, NoteError> {
    if bytes.len() < 6 || &bytes[..4] != NOTE_MAGIC {
        return Err(NoteError::BadHeader);
    }
    if u16::from_le_bytes([bytes[4], bytes[5]]) != NOTE_VERSION {
        return Err(NoteError::UnsupportedVersion);
    }
    let json = open(key, &bytes[..6], &bytes[6..]).map_err(|_| NoteError::Decrypt)?;
    let mut note: Note = serde_json::from_slice(&json).map_err(|_| NoteError::Json)?;
    if !valid_id(&note.id) {
        return Err(NoteError::BadId);
    }
    note.html = sanitize_html(&note.html);
    Ok(note)
}

// An authenticated deletion marker contains only the permanent ID, never note content.
pub const DELETED_MAGIC: &[u8; 4] = b"NSD1";

pub fn encode_deleted(key: &SecretKey, id: &str) -> Vec<u8> {
    let mut out = DELETED_MAGIC.to_vec();
    out.extend(seal(key, DELETED_MAGIC, id.as_bytes()));
    out
}

pub fn decode_deleted(key: &SecretKey, bytes: &[u8]) -> Option<String> {
    if !bytes.starts_with(DELETED_MAGIC) { return None; }
    let id = String::from_utf8(open(key, DELETED_MAGIC, &bytes[4..]).ok()?).ok()?;
    valid_id(&id).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::random_key;

    fn sample() -> Note {
        Note {
            id: new_note_id(),
            cor: Color::Azul,
            html: "<b>oi</b><script>x</script>".into(),
            criada_em: 1,
            editada_em: 2,
        }
    }

    #[test]
    fn encode_decode_roundtrip() {
        let k = random_key();
        let n = sample();
        let bytes = encode_note(&k, &n);
        let back = decode_note(&k, &bytes).unwrap();
        assert_eq!(back.id, n.id);
        assert_eq!(back.cor, Color::Azul);
        assert_eq!(back.html, "<b>oi</b>");
        assert_eq!((back.criada_em, back.editada_em), (1, 2));
    }

    #[test]
    fn decode_rejects_bad_magic() {
        let k = random_key();
        let mut bytes = encode_note(&k, &sample());
        bytes[0] = b'X';
        assert!(matches!(decode_note(&k, &bytes), Err(NoteError::BadHeader)));
    }

    #[test]
    fn decode_rejects_tampered_header() {
        let k = random_key();
        let mut bytes = encode_note(&k, &sample());
        bytes[4] = 2;
        assert!(decode_note(&k, &bytes).is_err());
    }

    #[test]
    fn decode_rejects_bad_ids() {
        let k = random_key();
        let good = new_note_id();
        let bad = [
            good.to_uppercase(),
            good[..31].to_string(),
            format!("{}g", &good[..31]),
            format!("{good}0"),
        ];
        for id in bad {
            let mut n = sample();
            n.id = id;
            let bytes = encode_note(&k, &n);
            assert!(matches!(decode_note(&k, &bytes), Err(NoteError::BadId)));
        }
    }

    #[test]
    fn decode_rejects_header_not_matching_aad() {
        let k = random_key();
        let json = serde_json::to_vec(&sample()).unwrap();
        let mut bytes = header().to_vec();
        bytes.extend(seal(&k, b"NSN1\x02\x00", &json));
        assert!(matches!(decode_note(&k, &bytes), Err(NoteError::Decrypt)));
    }

    #[test]
    fn color_serializes_lowercase() {
        assert_eq!(serde_json::to_string(&Color::Vermelho).unwrap(), "\"vermelho\"");
    }
}
