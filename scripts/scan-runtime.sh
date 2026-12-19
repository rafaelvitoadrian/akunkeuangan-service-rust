#!/bin/sh
# Linux x86_64 runner. Scan installed OS packages in the final image.
set -eu
image=${1:?provide image tag}
dir=$(mktemp -d)
trap 'rm -f "$dir/archive" "$dir/trivy"; rmdir "$dir"' EXIT
curl -fsSL --retry 3 https://github.com/aquasecurity/trivy/releases/download/v0.77.0/trivy_0.77.0_Linux-64bit.tar.gz -o "$dir/archive"
echo "c9504e6ff8184b91e8e7266c84ad8538f76347f1e5488e07cb083855883cd9a6  $dir/archive" | sha256sum -c -
tar -xzf "$dir/archive" -C "$dir" trivy
"$dir/trivy" image --scanners vuln --pkg-types os --image-src docker --no-progress --format json --output runtime-scan.json "$image"
python3 - <<'PY'
import json
report=json.load(open("runtime-scan.json"))
if not report["Metadata"].get("OS") or not any(r.get("Class")=="os-pkgs" for r in report.get("Results",[])):
    raise SystemExit("OS package inventory missing")
issues=[v for r in report.get("Results",[]) for v in r.get("Vulnerabilities",[])]
for v in issues:
    print(v["VulnerabilityID"],v["PkgName"],v["InstalledVersion"],v["Severity"],v.get("FixedVersion","pending upstream"))
print("OS findings:", len(issues))
if any(v.get("FixedVersion") and v["Severity"] in ("HIGH","CRITICAL") for v in issues):
    raise SystemExit("Upgrade affected OS packages before deployment")
PY
