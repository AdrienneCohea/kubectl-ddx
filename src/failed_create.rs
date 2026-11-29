#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailedCreateCause {
    WebhookUnreachable {
        webhook: Option<String>,
        service_url: Option<String>,
        detail: String,
    },
    WebhookDenied {
        webhook: Option<String>,
        detail: String,
    },
    ValidatingAdmissionPolicy {
        policy: Option<String>,
        detail: String,
    },
    PodSecurity {
        profile: Option<String>,
        detail: String,
    },
    ResourceQuota {
        quota: Option<String>,
        detail: String,
    },
    LimitRange {
        detail: String,
    },
    MissingServiceAccount {
        account: Option<String>,
        detail: String,
    },
    MissingPriorityClass {
        priority_class: Option<String>,
        detail: String,
    },
    Other {
        detail: String,
    },
}

impl FailedCreateCause {
    pub fn summary(&self) -> String {
        match self {
            Self::WebhookUnreachable { webhook, .. } => match webhook {
                Some(name) => format!("Blocked by unreachable/failing admission webhook '{name}'"),
                None => "Blocked by unreachable/failing admission webhook".to_string(),
            },
            Self::WebhookDenied { webhook, .. } => match webhook {
                Some(name) => format!("Pod creation denied by admission webhook '{name}'"),
                None => "Pod creation denied by admission webhook".to_string(),
            },
            Self::ValidatingAdmissionPolicy { policy, .. } => match policy {
                Some(name) => format!("Pod creation denied by ValidatingAdmissionPolicy '{name}'"),
                None => "Pod creation denied by ValidatingAdmissionPolicy".to_string(),
            },
            Self::PodSecurity { profile, .. } => match profile {
                Some(p) => format!("Pod violates PodSecurity standard '{p}'"),
                None => "Pod violates PodSecurity standard".to_string(),
            },
            Self::ResourceQuota { quota, .. } => match quota {
                Some(q) => format!("Blocked by ResourceQuota '{q}'"),
                None => "Blocked by namespace ResourceQuota".to_string(),
            },
            Self::LimitRange { .. } => "Blocked by namespace LimitRange constraints".to_string(),
            Self::MissingServiceAccount { account, .. } => match account {
                Some(sa) => format!("Referenced ServiceAccount '{sa}' not found"),
                None => "Referenced ServiceAccount not found".to_string(),
            },
            Self::MissingPriorityClass { priority_class, .. } => match priority_class {
                Some(pc) => format!("Referenced PriorityClass '{pc}' not found"),
                None => "Referenced PriorityClass not found".to_string(),
            },
            Self::Other { .. } => "Pod creation rejected by API server".to_string(),
        }
    }

    pub fn hints(&self) -> Vec<String> {
        let mut out = Vec::new();
        match self {
            Self::WebhookUnreachable { service_url, detail, .. } => {
                out.push(
                    "Hint: Webhook likely has failurePolicy: Fail and its backend pods/service are down or unreachable.".to_string(),
                );
                if let Some(url) = service_url {
                    out.push(format!("Webhook endpoint: {url}"));
                }
                out.push(format!("Raw error: {detail}"));
            }
            Self::WebhookDenied { detail, .. } => {
                out.push("Hint: Check cluster policy / admission controller rules (e.g. Kyverno, Gatekeeper).".to_string());
                out.push(format!("Raw error: {detail}"));
            }
            Self::ValidatingAdmissionPolicy { detail, .. } => {
                out.push("Hint: Update the pod template to satisfy the CEL ValidatingAdmissionPolicy.".to_string());
                out.push(format!("Raw error: {detail}"));
            }
            Self::PodSecurity { detail, .. } => {
                out.push("Hint: Adjust pod/container securityContext (e.g. runAsNonRoot, allowPrivilegeEscalation, capabilities.drop) to match namespace PSA enforcement.".to_string());
                out.push(format!("Raw error: {detail}"));
            }
            Self::ResourceQuota { detail, .. } => {
                out.push("Hint: Check `kubectl describe resourcequota` in this namespace or ensure containers specify requests/limits.".to_string());
                out.push(format!("Raw error: {detail}"));
            }
            Self::LimitRange { detail } => {
                out.push("Hint: Check `kubectl describe limitrange` in this namespace for min/max container/pod bounds.".to_string());
                out.push(format!("Raw error: {detail}"));
            }
            Self::MissingServiceAccount { detail, .. } => {
                out.push("Hint: Create the ServiceAccount in this namespace or fix `spec.serviceAccountName`.".to_string());
                out.push(format!("Raw error: {detail}"));
            }
            Self::MissingPriorityClass { detail, .. } => {
                out.push("Hint: Create the PriorityClass or fix `spec.priorityClassName`.".to_string());
                out.push(format!("Raw error: {detail}"));
            }
            Self::Other { detail } => {
                out.push(format!("Raw error: {detail}"));
            }
        }
        out
    }
}

pub fn classify_failed_create(message: &str) -> FailedCreateCause {
    let detail = message.trim().to_string();

    if let Some(webhook) = extract_after_delim(&detail, "failed calling webhook \"", "\"") {
        let service_url = extract_after_delim(&detail, "Post \"", "\"");
        return FailedCreateCause::WebhookUnreachable {
            webhook: Some(webhook),
            service_url,
            detail,
        };
    }

    if detail.contains("denied the request")
        && let Some(webhook) = extract_after_delim(&detail, "admission webhook \"", "\"")
    {
        return FailedCreateCause::WebhookDenied {
            webhook: Some(webhook),
            detail,
        };
    }

    if let Some(policy) = extract_after_delim(&detail, "ValidatingAdmissionPolicy '", "'") {
        return FailedCreateCause::ValidatingAdmissionPolicy {
            policy: Some(policy),
            detail,
        };
    }

    if let Some(profile) = extract_after_delim(&detail, "violates PodSecurity \"", "\"") {
        return FailedCreateCause::PodSecurity {
            profile: Some(profile),
            detail,
        };
    }

    if let Some(quota) = extract_quota_name(&detail) {
        return FailedCreateCause::ResourceQuota {
            quota: Some(quota),
            detail,
        };
    }

    if detail.contains("exceeded quota:") || detail.contains("failed quota:") {
        return FailedCreateCause::ResourceQuota {
            quota: None,
            detail,
        };
    }

    if detail.contains("is forbidden: [")
        && (detail.contains("per Pod") || detail.contains("per Container"))
    {
        return FailedCreateCause::LimitRange { detail };
    }

    if detail.contains("not found")
        && let Some(account) = extract_after_delim(&detail, "serviceaccount \"", "\"")
    {
        return FailedCreateCause::MissingServiceAccount {
            account: Some(account),
            detail,
        };
    }

    if let Some(pc) = extract_after_delim(&detail, "no PriorityClass with name \"", "\"") {
        return FailedCreateCause::MissingPriorityClass {
            priority_class: Some(pc),
            detail,
        };
    }

    FailedCreateCause::Other { detail }
}

fn extract_after_delim(haystack: &str, prefix: &str, end_delim: &str) -> Option<String> {
    let start = haystack.find(prefix)? + prefix.len();
    let rest = &haystack[start..];
    let end = rest.find(end_delim)?;
    let extracted = rest[..end].trim();
    if extracted.is_empty() {
        None
    } else {
        Some(extracted.to_string())
    }
}

fn extract_quota_name(haystack: &str) -> Option<String> {
    for prefix in ["exceeded quota: ", "failed quota: "] {
        if let Some(start) = haystack.find(prefix) {
            let rest = &haystack[start + prefix.len()..];
            let end = rest.find([',', ':', ' ']).unwrap_or(rest.len());
            let name = rest[..end].trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_unreachable_webhook() {
        let msg = r#"Error creating: Internal error occurred: failed calling webhook "sidecar-injector.istio.io": failed to call webhook: Post "https://istiod.istio-system.svc:443/inject?timeout=10s": dial tcp 10.96.0.10:443: connect: connection refused"#;
        let cause = classify_failed_create(msg);
        assert_eq!(
            cause,
            FailedCreateCause::WebhookUnreachable {
                webhook: Some("sidecar-injector.istio.io".into()),
                service_url: Some("https://istiod.istio-system.svc:443/inject?timeout=10s".into()),
                detail: msg.into(),
            }
        );
    }

    #[test]
    fn classifies_denied_webhook() {
        let msg = r#"Error creating: admission webhook "validation.gatekeeper.sh" denied the request: [denied by k8srequiredlabels] you must provide labels"#;
        let cause = classify_failed_create(msg);
        assert_eq!(
            cause,
            FailedCreateCause::WebhookDenied {
                webhook: Some("validation.gatekeeper.sh".into()),
                detail: msg.into(),
            }
        );
    }

    #[test]
    fn classifies_validating_admission_policy() {
        let msg = r#"Error creating: pods "api-7d9f-xyz" is forbidden: ValidatingAdmissionPolicy 'require-non-root' with binding 'require-non-root-binding' denied request: containers must not run as root"#;
        let cause = classify_failed_create(msg);
        assert_eq!(
            cause,
            FailedCreateCause::ValidatingAdmissionPolicy {
                policy: Some("require-non-root".into()),
                detail: msg.into(),
            }
        );
    }

    #[test]
    fn classifies_pod_security() {
        let msg = r#"Error creating: pods "api-7d9f-xyz" is forbidden: violates PodSecurity "restricted:latest": allowPrivilegeEscalation != false"#;
        let cause = classify_failed_create(msg);
        assert_eq!(
            cause,
            FailedCreateCause::PodSecurity {
                profile: Some("restricted:latest".into()),
                detail: msg.into(),
            }
        );
    }

    #[test]
    fn classifies_resource_quota_exceeded_and_failed() {
        let msg1 = r#"Error creating: pods "api-7d9f-xyz" is forbidden: exceeded quota: compute-resources, requested: cpu=500m, used: cpu=3800m, limited: cpu=4"#;
        assert_eq!(
            classify_failed_create(msg1),
            FailedCreateCause::ResourceQuota {
                quota: Some("compute-resources".into()),
                detail: msg1.into(),
            }
        );

        let msg2 = r#"Error creating: pods "api-7d9f-xyz" is forbidden: failed quota: compute-resources: must specify limits.cpu for: app"#;
        assert_eq!(
            classify_failed_create(msg2),
            FailedCreateCause::ResourceQuota {
                quota: Some("compute-resources".into()),
                detail: msg2.into(),
            }
        );
    }

    #[test]
    fn classifies_limit_range() {
        let msg = r#"Error creating: pods "api-7d9f-xyz" is forbidden: [maximum cpu usage per Pod is 2, but limit is 4]"#;
        assert_eq!(
            classify_failed_create(msg),
            FailedCreateCause::LimitRange { detail: msg.into() }
        );
    }

    #[test]
    fn classifies_missing_service_account_and_priority_class() {
        let sa_msg = r#"Error creating: pods "api-7d9f-xyz" is forbidden: error looking up service account app-ns/my-sa: serviceaccount "my-sa" not found"#;
        assert_eq!(
            classify_failed_create(sa_msg),
            FailedCreateCause::MissingServiceAccount {
                account: Some("my-sa".into()),
                detail: sa_msg.into(),
            }
        );

        let pc_msg = r#"Error creating: pods "api-7d9f-xyz" is forbidden: no PriorityClass with name "high-priority" was found"#;
        assert_eq!(
            classify_failed_create(pc_msg),
            FailedCreateCause::MissingPriorityClass {
                priority_class: Some("high-priority".into()),
                detail: pc_msg.into(),
            }
        );
    }
}
