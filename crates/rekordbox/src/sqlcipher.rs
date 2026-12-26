//! SQLCipher 4 page encryption, for OneLibrary's `exportLibrary.db`.
//!
//! Linking SQLCipher itself would bring in OpenSSL, which needs a native Perl to
//! build on Windows. The file format is small, so it is implemented here: each
//! 4096-byte page is AES-256-CBC encrypted and ends with an 80-byte reserve that
//! holds the IV and an HMAC-SHA512. The key comes from PBKDF2 with the first 16
//! bytes of the file as salt.

use aes::Aes256;
use anyhow::{Result, bail, ensure};
use cbc::cipher::block_padding::NoPadding;
use cbc::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use hmac::{Hmac, Mac};
use sha2::Sha512;

pub const PAGE: usize = 4096;
/// Space each page must leave free at its end.
pub const RESERVE: usize = 80;
const IV: usize = 16;
const SALT: usize = 16;
const HEADER: &[u8; 16] = b"SQLite format 3\0";

struct Keys {
    page: [u8; 32],
    mac: [u8; 32],
}

fn keys(passphrase: &[u8], salt: &[u8]) -> Keys {
    let mut page = [0; 32];
    pbkdf2::pbkdf2_hmac::<Sha512>(passphrase, salt, 256_000, &mut page);
    let mac_salt: Vec<u8> = salt.iter().map(|b| b ^ 0x3a).collect();
    let mut mac = [0; 32];
    pbkdf2::pbkdf2_hmac::<Sha512>(&page, &mac_salt, 2, &mut mac);
    Keys { page, mac }
}

fn page_mac(k: &Keys, body_and_iv: &[u8], number: u32) -> Hmac<Sha512> {
    let mut m = <Hmac<Sha512> as Mac>::new_from_slice(&k.mac).expect("HMAC takes any key length");
    m.update(body_and_iv);
    m.update(&number.to_le_bytes());
    m
}

/// Turns an encrypted file into a plain SQLite file image.
pub fn decrypt(file: &[u8], passphrase: &[u8]) -> Result<Vec<u8>> {
    ensure!(!file.is_empty() && file.len().is_multiple_of(PAGE), "not an encrypted SQLite file");
    let k = keys(passphrase, &file[..SALT]);
    let mut out = file.to_vec();
    for (i, page) in out.as_chunks_mut::<PAGE>().0.iter_mut().enumerate() {
        let skip = if i == 0 { SALT } else { 0 };
        let body = PAGE - RESERVE;
        if page_mac(&k, &page[skip..body + IV], i as u32 + 1).verify_slice(&page[body + IV..]).is_err() {
            bail!(if i == 0 { "wrong key or unsupported encryption" } else { "damaged page in the encrypted library" });
        }
        let iv: [u8; IV] = page[body..body + IV].try_into()?;
        cbc::Decryptor::<Aes256>::new(&k.page.into(), &iv.into())
            .decrypt_padded_mut::<NoPadding>(&mut page[skip..body])
            .map_err(|_| anyhow::anyhow!("decryption failed"))?;
        if i == 0 {
            page[..SALT].copy_from_slice(HEADER);
            // Open as a rollback-journal database; there is no WAL file to go with it.
            page[18] = 1;
            page[19] = 1;
        }
    }
    Ok(out)
}

/// Encrypts a plain SQLite image that was created with [`RESERVE`] free bytes per page.
pub fn encrypt(plain: &[u8], passphrase: &[u8]) -> Result<Vec<u8>> {
    ensure!(plain.len() >= PAGE && plain.len().is_multiple_of(PAGE), "unexpected database size");
    ensure!(&plain[..SALT] == HEADER, "not a SQLite database");
    ensure!(plain[16..18] == (PAGE as u16).to_be_bytes() && plain[20] as usize == RESERVE, "unexpected page layout");
    let salt: [u8; SALT] = rand::random();
    let k = keys(passphrase, &salt);
    let mut out = plain.to_vec();
    for (i, page) in out.as_chunks_mut::<PAGE>().0.iter_mut().enumerate() {
        let skip = if i == 0 { SALT } else { 0 };
        let body = PAGE - RESERVE;
        let iv: [u8; IV] = rand::random();
        cbc::Encryptor::<Aes256>::new(&k.page.into(), &iv.into())
            .encrypt_padded_mut::<NoPadding>(&mut page[skip..body], body - skip)
            .map_err(|_| anyhow::anyhow!("encryption failed"))?;
        page[body..body + IV].copy_from_slice(&iv);
        let tag = page_mac(&k, &page[skip..body + IV], i as u32 + 1).finalize().into_bytes();
        page[body + IV..].copy_from_slice(&tag);
        if i == 0 {
            page[..SALT].copy_from_slice(&salt);
        }
    }
    Ok(out)
}
