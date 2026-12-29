#!/usr/bin/env bash
# Chuẩn bị build trên GitHub Actions (workflow gọi script này, nên chỉnh ở đây không cần sửa workflow).
# - Đánh số phiên bản <major>.<minor>.<số lần chạy>
# - Tăng tốc: tắt LTO, tăng codegen-units khi build trên CI; Windows tắt Defender quét thời gian thực
set -euo pipefail
cd "$(dirname "$0")/../.."

base=$(grep -m1 '"version"' desktop/src-tauri/tauri.conf.json | sed -E 's/.*"([0-9]+)\.([0-9]+)\.[0-9]+".*/\1.\2/')
# +100: workflow "Build & release" đếm lại từ 1, cộng thêm để luôn lớn hơn các bản đã phát hành (0.2.1)
v="$base.$((100 + ${GITHUB_RUN_NUMBER:-0}))"
echo "Phiên bản $v"
sed -i.bak -E "s/\"version\": \"[0-9.]+\"/\"version\": \"$v\"/" desktop/src-tauri/tauri.conf.json
sed -i.bak -E "s/^version = \"[0-9.]+\"/version = \"$v\"/" desktop/src-tauri/Cargo.toml
rm -f desktop/src-tauri/*.bak

# Biến môi trường cho các bước sau (build)
if [ -n "${GITHUB_ENV:-}" ]; then
  {
    echo "CARGO_PROFILE_RELEASE_LTO=false"
    echo "CARGO_PROFILE_RELEASE_CODEGEN_UNITS=256"
    echo "CARGO_INCREMENTAL=0"
    echo "CARGO_NET_RETRY=10"
  } >> "$GITHUB_ENV"
fi

if [ "${RUNNER_OS:-}" = "Windows" ]; then
  # Defender quét từng file khi biên dịch làm build Windows chậm gấp nhiều lần
  powershell -NoProfile -Command "Set-MpPreference -DisableRealtimeMonitoring \$true; Add-MpPreference -ExclusionPath '$PWD','$USERPROFILE\\.cargo'" || true
fi
