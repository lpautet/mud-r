use hmac::Hmac;
use sha2::Sha256;

#[test]
fn existing_password_hashes_remain_compatible() {
    // Existing player records store the first 16 bytes of PBKDF2-HMAC-SHA256.
    let mut actual = [0_u8; 16];
    pbkdf2::pbkdf2::<Hmac<Sha256>>(b"correct horse battery staple", b"Alice", 4, &mut actual)
        .unwrap();
    assert_eq!(
        actual,
        [
            0xec, 0x3c, 0x75, 0x5c, 0xb5, 0xb9, 0x2c, 0x2a, 0x29, 0x9d, 0xb5, 0x70, 0xa2, 0x81,
            0x54, 0x06
        ],
    );
}
