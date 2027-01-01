//! 导航策略：哪些地址留在窗口内、哪些交给系统浏览器或登录弹窗。

use url::Url;

pub const HOME_URL: &str = "https://chat.deepseek.com";

// 仅 deepseek.com 及其子域在窗口内打开
pub fn is_internal_host(uri: &Url) -> bool {
    host_is(uri, "deepseek.com")
}

const AUTH_HOSTS: &[&str] = &[
    "appleid.apple.com",
    "idmsa.apple.com",
    "accounts.google.com",
    "login.microsoftonline.com",
    "login.live.com",
    "github.com",
    "open.weixin.qq.com",
    "open.weibo.com",
    "graph.qq.com",
];

// 第三方登录页：精确匹配或其子域
pub fn is_auth_host(uri: &Url) -> bool {
    AUTH_HOSTS.iter().any(|base| host_is(uri, base))
}

// Url 解析后 host 已是小写；要求等于 base，或是以 "." 分隔的子域（evil-deepseek.com 不算）
fn host_is(uri: &Url, base: &str) -> bool {
    let Some(host) = uri.host_str() else { return false };
    host == base
        || (host.len() > base.len()
            && host.ends_with(base)
            && host.as_bytes()[host.len() - base.len() - 1] == b'.')
}

pub fn is_http(uri: &Url) -> bool {
    matches!(uri.scheme(), "http" | "https")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn is_internal_host_allowed_host_returns_true() {
        for address in ["https://deepseek.com/", "https://chat.deepseek.com/", "https://a.b.deepseek.com/x"] {
            assert!(is_internal_host(&url(address)), "{address}");
        }
    }

    #[test]
    fn is_internal_host_other_host_returns_false() {
        for address in ["https://evil-deepseek.com/", "https://deepseek.com.evil.com/", "https://example.com/"] {
            assert!(!is_internal_host(&url(address)), "{address}");
        }
    }

    #[test]
    fn is_auth_host_allowed_host_returns_true() {
        for address in [
            "https://accounts.google.com/",
            "https://appleid.apple.com/",
            "https://github.com/login",
            "https://login.microsoftonline.com/x",
            "https://open.weixin.qq.com/",
        ] {
            assert!(is_auth_host(&url(address)), "{address}");
        }
    }

    #[test]
    fn is_auth_host_other_host_returns_false() {
        for address in ["https://google.com/", "https://evilgithub.com/", "https://example.com/"] {
            assert!(!is_auth_host(&url(address)), "{address}");
        }
    }

    // 常见伪装：userinfo 冒充主机、大小写混写、无 host 的 scheme
    #[test]
    fn is_internal_host_lookalike_returns_false() {
        for address in [
            "https://deepseek.com@evil.com/",
            "https://evil.com/deepseek.com",
            "https://evil.com/?u=deepseek.com",
        ] {
            assert!(!is_internal_host(&url(address)), "{address}");
        }
        assert!(is_internal_host(&url("https://CHAT.DeepSeek.com/")));
        assert!(!is_internal_host(&url("mailto:a@deepseek.com")));
    }
}
