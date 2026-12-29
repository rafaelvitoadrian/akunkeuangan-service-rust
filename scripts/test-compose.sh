#!/bin/sh
# Disposable Compose project only. Never reads .env files or contacts the user's database.
set -eu
image=${1:?Usage: sh scripts/test-compose.sh IMAGE}
project="akun-compose-${CI_JOB_ID:-$$}"
env_file=$(mktemp)
cat > "$env_file" <<'ENV'
POSTGRES_PASSWORD=isolated_owner_password
POSTGRES_APP_PASSWORD=isolated_app_password
POSTGRES_BOOTSTRAP_USER=smoke@example.test|isolated_user_password
POSTGRES_HOST_PORT=55432
HOST_PORT=59091
ENV
export AKUN_POSTGRES_IMAGE="$image"
compose() { docker compose --project-name "$project" --env-file "$env_file" -f compose.postgres.yaml "$@"; }
cleanup() {
    compose down --volumes >/dev/null 2>&1 || true
    rm -f "$env_file"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
start() {
    compose up --detach --no-build --wait --wait-timeout 120 akunkeuangan-rs || { compose logs --tail 40; exit 1; }
}
sql() { compose exec -T postgres psql -U akunkeuangan -d akunkeuangan -Atc "$1"; }
expect() {
    if [ "$2" != "$3" ]; then echo "Compose smoke: $1: expected $2, got $3"; exit 1; fi
}
start
# Installations from before the separate role hold data owned by the superuser.
sql 'DROP OWNED BY akunkeuangan_app; DROP ROLE akunkeuangan_app' >/dev/null
compose down >/dev/null
start
expect 'API database users' akunkeuangan_app \
    "$(sql "SELECT DISTINCT usename FROM pg_stat_activity WHERE application_name='akunkeuangan-rs'")"
expect 'administrative role' f "$(sql "SELECT rolsuper OR rolcreatedb OR rolcreaterole FROM pg_roles WHERE rolname='akunkeuangan_app'")"
if compose exec -T akunkeuangan-rs env | grep -q isolated_owner_password; then
    echo 'Compose smoke: the API received the owner password'; exit 1
fi
api=http://127.0.0.1:59091
token=$(curl --fail --silent --max-time 10 --data 'email=smoke%40example.test&password=isolated_user_password' \
    "$api/api/v1/user/login" | sed -n 's/.*"token":"\([^"]*\)".*/\1/p')
test -n "$token"
status() { curl --silent --max-time 10 --output /dev/null --write-out '%{http_code}' -H "Authorization: Bearer $token" "$@"; }
expect 'upload' 200 "$(status -H 'roles: Administration' -F 'file=@/etc/hostname;filename=sample.txt' "$api/fileupload")"
expect 'stored uploads' 1 "$(compose exec -T akunkeuangan-rs find /app/uploads -type f -name 'sample_*.txt' | wc -l | tr -d ' ')"
expect 'logout' 200 "$(status -X POST "$api/api/v1/user/logout")"
expect 'token after logout' 401 "$(status "$api/api/v1/akunkeuangan")"
echo 'Compose smoke passed: restricted role, upgrade of an existing volume, writable uploads, logout.'
