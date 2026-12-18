use std::collections::HashMap;
use std::slice;
use std::sync::Mutex;
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows::core::{HSTRING, PWSTR};

const CREDENTIAL_PREFIX: &str = "OpenCluely:BYOK:";

/// Keys already read from Credential Manager, by provider (`None`: no key stored). A request
/// used to read Credential Manager for every route; now it is read once. `store_api_key` and
/// `delete_api_key` keep it current, and [`clear_api_key_cache`] drops it.
static KEY_CACHE: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);

pub fn clear_api_key_cache() {
    if let Ok(mut cache) = KEY_CACHE.lock() {
        *cache = None;
    }
}

fn cache_key(provider: &str, value: Option<String>) {
    if let Ok(mut cache) = KEY_CACHE.lock() {
        cache
            .get_or_insert_with(HashMap::new)
            .insert(provider.trim().to_ascii_lowercase(), value);
    }
}

fn target_name(provider: &str) -> String {
    format!(
        "{CREDENTIAL_PREFIX}{}",
        provider.trim().to_ascii_lowercase()
    )
}

/// Persists a provider API key inside Windows Credential Manager (`CRED_TYPE_GENERIC`).
pub fn store_api_key(provider: &str, secret: &str) -> Result<(), String> {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return delete_api_key(provider);
    }

    let target = HSTRING::from(target_name(provider));
    let mut secret_bytes = trimmed.as_bytes().to_vec();
    let user = HSTRING::from("opencluely-local-user");

    let cred = CREDENTIALW {
        Flags: Default::default(),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_ptr().cast_mut()),
        Comment: PWSTR::null(),
        LastWritten: Default::default(),
        CredentialBlobSize: secret_bytes.len() as u32,
        CredentialBlob: secret_bytes.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: PWSTR::null(),
        UserName: PWSTR(user.as_ptr().cast_mut()),
    };

    unsafe { CredWriteW(&cred, 0) }
        .map_err(|e| format!("CredWriteW failed for provider `{provider}`: {e}"))?;
    cache_key(provider, Some(trimmed.to_string()));
    Ok(())
}

/// Retrieves a provider API key from Windows Credential Manager if stored.
pub fn load_api_key(provider: &str) -> Option<String> {
    let name = provider.trim().to_ascii_lowercase();
    if let Ok(cache) = KEY_CACHE.lock()
        && let Some(hit) = cache.as_ref().and_then(|m| m.get(&name))
    {
        return hit.clone();
    }
    let read = read_api_key(provider);
    cache_key(provider, read.clone());
    read
}

fn read_api_key(provider: &str) -> Option<String> {
    let target = HSTRING::from(target_name(provider));
    let mut cred_ptr: *mut CREDENTIALW = std::ptr::null_mut();

    let ok = unsafe { CredReadW(&target, CRED_TYPE_GENERIC, None, &mut cred_ptr) };
    if ok.is_err() || cred_ptr.is_null() {
        return None;
    }

    let extracted = unsafe {
        let cred = &*cred_ptr;
        if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
            None
        } else {
            let bytes =
                slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize);
            String::from_utf8(bytes.to_vec()).ok()
        }
    };
    unsafe {
        CredFree(cred_ptr.cast());
    }
    extracted.filter(|s| !s.is_empty())
}

/// Removes a stored provider API key from Windows Credential Manager.
pub fn delete_api_key(provider: &str) -> Result<(), String> {
    let target = HSTRING::from(target_name(provider));
    let _ = unsafe { CredDeleteW(&target, CRED_TYPE_GENERIC, None) };
    cache_key(provider, None);
    Ok(())
}

/// Redacts common API key prefixes and bearer secrets before writing diagnostics or logs.
pub fn redact_sensitive_tokens(text: &str) -> String {
    text.split_whitespace()
        .map(|token| {
            let lower = token.to_ascii_lowercase();
            if token.starts_with("AIza")
                || token.starts_with("sk-")
                || token.starts_with("gsk_")
                || lower.starts_with("bearer=")
            {
                "[REDACTED]".to_string()
            } else {
                token.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_sensitive_tokens_masks_provider_secrets() {
        let msg = "Authorization failed using AIzaSyTest123456 and sk-proj-abc123 on endpoint";
        let sanitized = redact_sensitive_tokens(msg);
        assert!(!sanitized.contains("AIzaSyTest123456"));
        assert!(!sanitized.contains("sk-proj-abc123"));
        assert!(sanitized.contains("[REDACTED]"));
    }
}
