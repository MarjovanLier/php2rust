fn php_strrev(text: &str) -> String {
    let bytes: Vec<u8> = text.bytes().rev().collect();
    String::from_utf8_lossy(&bytes).into_owned()
}
