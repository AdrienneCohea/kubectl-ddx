use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

#[test]
fn readme_exists_and_repo_contains_no_legacy_why_identifiers() {
    let root = repo_root();
    let readme_path = root.join("README.md");
    assert!(readme_path.exists(), "README.md must exist at repo root");
    let readme = fs::read_to_string(&readme_path).unwrap();
    assert!(readme.contains("kubectl ddx"));
    assert!(readme.contains("kubectl krew install"));
    assert!(readme.contains("KDDX_"));

    let mut files = vec![
        root.join("Cargo.toml"),
        readme_path,
        root.join(".krew.yaml"),
    ];
    for rel in ["src", "playground", "scripts", ".github"] {
        collect_files(&root.join(rel), &mut files);
    }

    let forbidden = [
        "kubectl-why",
        "kubernetes-why",
        "kubectl why",
        "KWHY_",
        "why-playground",
        "why-webhook-trap",
    ];

    for file in files {
        let raw = fs::read_to_string(&file)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", file.display()));
        // In src/*.rs, only scan production code above #[cfg(test)] so negative unit test assertions don't self-trigger.
        let scanned = if file.starts_with(root.join("src")) {
            raw.split("#[cfg(test)]").next().unwrap_or(&raw)
        } else {
            raw.as_str()
        };
        for needle in forbidden {
            assert!(
                !scanned.contains(needle),
                "found legacy token '{needle}' in {}",
                file.display()
            );
        }
    }
}

#[test]
fn playground_webhook_selector_and_pod_template_labels_match() {
    let workloads =
        fs::read_to_string(repo_root().join("playground").join("broken-workloads.yaml")).unwrap();

    let docs: Vec<&str> = workloads.split("\n---\n").collect();
    let webhook_doc = docs
        .iter()
        .find(|d| d.contains("kind: ValidatingWebhookConfiguration"))
        .expect("missing ValidatingWebhookConfiguration in broken-workloads.yaml");
    let deploy_doc = docs
        .iter()
        .find(|d| d.contains("name: failed-create-webhook"))
        .expect("missing failed-create-webhook Deployment in broken-workloads.yaml");

    assert!(
        webhook_doc.contains("name: ddx-playground-broken-webhook"),
        "webhook should be named ddx-playground-broken-webhook"
    );
    assert!(
        webhook_doc.contains("ddx-webhook-trap: \"true\""),
        "webhook objectSelector must match ddx-webhook-trap: \"true\""
    );
    assert!(
        deploy_doc.contains("ddx-webhook-trap: \"true\""),
        "failed-create-webhook pod template must carry ddx-webhook-trap: \"true\""
    );
}
