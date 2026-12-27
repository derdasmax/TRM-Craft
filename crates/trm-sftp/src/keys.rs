//! SSH-Schlüssel: Host-Key des Servers und öffentliche Schlüssel der Benutzer.

use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::ssh_key::LineEnding;
use russh::keys::{HashAlg, PrivateKey, PublicKey};

/// Neuer Ed25519-Host-Key im OpenSSH-Format.
pub fn generate_host_key() -> Result<String, String> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| e.to_string())?;
    let k = PrivateKey::from(Ed25519Keypair::from_seed(&seed));
    k.to_openssh(LineEnding::LF).map(|t| t.to_string()).map_err(|e| e.to_string())
}

pub fn parse_host_key(text: &str) -> Result<PrivateKey, String> {
    PrivateKey::from_openssh(text.trim_start()).map_err(|e| format!("Der Host-Key ist nicht lesbar: {e}"))
}

/// Fingerprint im üblichen Format `SHA256:…`, wie ihn WinSCP, FileZilla und OpenSSH anzeigen.
pub fn fingerprint(host_key: &str) -> Result<String, String> {
    Ok(parse_host_key(host_key)?.public_key().fingerprint(HashAlg::Sha256).to_string())
}

/// Prüft einen öffentlichen Schlüssel (`ssh-ed25519 AAAA… kommentar`). Private Schlüssel werden abgelehnt.
pub fn parse_public(line: &str) -> Result<PublicKey, String> {
    if line.contains("PRIVATE KEY") || line.contains("PuTTY-User-Key-File") {
        return Err("Das ist ein PRIVATER Schlüssel. Trage nur den öffentlichen Schlüssel (.pub) ein.".into());
    }
    PublicKey::from_openssh(line.trim()).map_err(|_| "Das ist kein gültiger öffentlicher SSH-Schlüssel.".into())
}
