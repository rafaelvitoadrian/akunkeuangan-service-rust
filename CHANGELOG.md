# Changelog

## Unreleased

- Behavior change: `nominal` must be above 0 when a transaction is created or
  updated; other values return 400. `jenis` decides the direction.
- Login attempts are limited per client and username, with growing delays of 5 to
  60 seconds after five attempts. `AKUN_GATEWAY_SECRET` lets the website gateway
  pass on the visitor's address. See docs/RAILWAY.md.
- Optional export of metrics and warnings to Grafana over OTLP, off unless
  `OTEL_EXPORTER_OTLP_ENDPOINT` is set. A slow or unreachable Grafana does not
  affect requests. See docs/GRAFANA.md for the settings and a dashboard.
- Optional `search`, direction, category and date filters, `sort_by`/`sort_order`
  and `page`/`limit` on the transaction, category, account and user lists.
  Requests without them keep the previous response. See docs/LIST-QUERY.md.
- Behavior change: account `saldo` now includes active transactions that the
  legacy settlement engine never settled. It stayed 0 for new accounts before.
- `GET /api/v1/transaksikeuangan/report` returns totals per category, chart
  points and three-month averages.
- `GET /api/v1/transaksikeuangan/overview` returns the home screen's daily series
  and the categories of the current week and month in one request; reports also
  carry `opening_balance` and `closing_balance`.
- Audit trail in the format of the Java service: every create, update and delete
  and every login attempt is recorded and can be searched through
  `/event/events` and `/event/evententries`. See docs/AUDIT.md. Migration
  `202612290001` adds the `auditevent` table; images without it refuse to start
  on a migrated database.
- `JWT_SIGNING_KEY` keeps sessions valid across restarts and replicas. Without it
  the key stays random per start. See docs/RAILWAY.md.
- `POST /api/v1/user/logout` ends all sessions of the signed-in user, on every
  device.
- Breaking for Compose: `POSTGRES_APP_PASSWORD` is required. A one-shot `migrate`
  service uses the owner's credentials; the API connects with a restricted role.
  Existing volumes are upgraded in place. Uploads now have their own volume.
- `akunkeuangan_service migrate` updates the schema and the `POSTGRES_APP_USER`
  role, then exits.
- Behavior changes: scheduling the end of the last administrator's rights returns
  409; `POSTGRES_BOOTSTRAP_ADMIN_EMAIL` grants rights once per user; own password
  changes share the login limit of 10 per minute; `lastUpdateUser` is null for
  users without the View level; backends other than PostgreSQL listen on
  127.0.0.1 unless `ALLOW_UNCHECKED_BACKEND=true`.
- Master user emails are unique in the database. Existing duplicates only log a
  warning at startup until they are resolved.
- Base images are pinned by digest, and the Railway CLI by checksum.
- CI publishes the tested image for amd64 and arm64 to GitHub Packages, and the
  Compose files use it by default. Set `AKUN_IMAGE_REGISTRY` to keep another
  registry. Installation guide: `docs/DOCKER.md`.
- `GET /api/v1/akunkeuangan/test` also returns the user's permanent ID in the
  `X-User-Id` header. Tebby uses it to keep chat history with its owner when an
  email address is reused.
- Migration `202612290002` registers the functions behind every menu. On a new
  installation the first administrator receives all of them, so the web app can be
  used and roles can be created right away. Existing functions, roles and levels
  stay as they are. Older images refuse to start on a migrated database.
- Behavior change: creating, changing or archiving accounts, categories and
  transactions needs Initiate on `AkunKeuangan`, `Category` or `Transaction`, as the
  web and mobile apps already required. Other callers get 406. Reading own data
  is unchanged.
- Faster login and permission check on a distant database: 3 instead of 12-13
  database round trips each. Pooled connections are checked only after 5 idle
  seconds, and 3 instead of 1 stay open.
- `POST /api/v1/transfer` moves money between two accounts of the user. Transfers
  change both balances and are left out of reports, summaries and budgets.
- `/api/v1/budget` stores weekly or monthly spending limits per account or
  category and returns what was spent, what is left and a projection. Migration
  `202612310001` adds the `budget` table and `transaksikeuangan.transfer_id`;
  images without it refuse to start on a migrated database, so back up first.

## 1.0.1 - Unreleased

Security release. Replace every 1.0.0 deployment.

- Enforce record ownership and `UserAccount` permissions on user, account,
  category, transaction and upload endpoints.
- Upgrade legacy password hashes to Argon2id and rotate sessions after
  credential changes.
- Limit login attempts and gate builds on RustSec and Trivy checks.
- Behavior changes: new passwords need 12 characters; text fields accept 4,000
  characters and decimals 38 digits on each side; removing the last
  administrator returns 409; Compose publishes the API on 127.0.0.1 only.

## 1.0.0 - 2026-11-06

First prepared open-source release; public publication is a separate step.

- PostgreSQL is the default Rust backend with startup schema migrations.
- HTTP request/response compatibility covers financial accounts, categories,
  transactions, users, roles/profiles, validation and lifecycle behavior.
- Transaction lists batch relationship queries and support gzip while keeping
  the existing JSON response shape.
- Standalone Rust runtime; no Python, Java or Oracle client in the default image.
- MIT license, contributor/security guidance and sanitized public source bundle.
- Compose deployments for `latest` and pinned `1.0.0` images.
- Stable Git tags publish normalized version tags plus rolling image aliases.
- Images require runtime database configuration; no production DB target baked in.

JMS connectivity, settlement processing and audit writes remain deferred.
This version does not claim complete parity for those subsystems or a new
production load/security certification. See the release guide for validation.
