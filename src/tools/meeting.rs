//! 从日程内容里识别线上会议的入会链接。
//!
//! 日历邀请可能来自陌生人，因此只接受常见会议服务的 https 入会地址，其他链接一律忽略。
//! 链接只在用户点击「加入会议」后交给默认浏览器。

// Copyright (c) 2026 小唐的Token and Daozai contributors. MIT, see THIRD-PARTY-NOTICES.
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Service {
    Tencent,
    Feishu,
    DingTalk,
    Teams,
    Zoom,
    Meet,
    Webex,
}

/// 链接所属的会议服务。域名和入会路径都要对得上，帮助页、拨入号码和会议设置不算。
pub(crate) fn service(raw: &str) -> Option<Service> {
    let url = url::Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    let host = url.host_str()?;
    let path = url.path();
    let under = |domain: &str| {
        host == domain
            || host
                .strip_suffix(domain)
                .is_some_and(|head| head.ends_with('.'))
    };
    let starts = |prefixes: &[&str]| {
        prefixes
            .iter()
            .any(|prefix| path.len() > prefix.len() && path.starts_with(prefix))
    };
    match host {
        "meeting.tencent.com" | "voovmeeting.com" | "www.voovmeeting.com"
            if starts(&["/dm/", "/dw/", "/s/", "/p/"]) =>
        {
            Some(Service::Tencent)
        }
        "vc.feishu.cn" | "vc.larksuite.com" if starts(&["/j/"]) => Some(Service::Feishu),
        "meeting.dingtalk.com" if path.len() > 1 => Some(Service::DingTalk),
        "teams.microsoft.com" | "teams.live.com" if starts(&["/l/meetup-join/", "/meet/"]) => {
            Some(Service::Teams)
        }
        "meet.google.com" if path.len() > 1 => Some(Service::Meet),
        _ if (under("zoom.us") || under("zoom.com.cn"))
            && starts(&["/j/", "/w/", "/my/", "/s/"]) =>
        {
            Some(Service::Zoom)
        }
        _ if under("webex.com") && (starts(&["/meet/"]) || path.ends_with("/j.php")) => {
            Some(Service::Webex)
        }
        _ => None,
    }
}

/// 取文本里第一个入会链接。
pub(crate) fn find(text: &str) -> Option<String> {
    static URL: OnceLock<regex::Regex> = OnceLock::new();
    let url = URL.get_or_init(|| {
        regex::Regex::new(r#"(?i)https://[a-z0-9.-]+/[a-z0-9\-._~:/?#@!$&'*+,;=%]+"#).unwrap()
    });
    url.find_iter(text).find_map(|hit| {
        // HTML 正文会把 & 写成 &amp;，句末标点不属于链接。
        let link = hit.as_str().replace("&amp;", "&");
        let link = link.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*']);
        service(link).map(|_| link.to_owned())
    })
}
