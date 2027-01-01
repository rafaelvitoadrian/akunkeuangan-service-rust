# akunkeuangan-service-rust

Version **1.0.1**, licensed under [MIT](LICENSE).

Public source: https://github.com/rafaelvitoadrian/akunkeuangan-service-rust.
Validation: [release checks](docs/RELEASE-VALIDATION.md).
GitHub Actions tests this source and publishes the tested image for amd64 and
arm64 to `ghcr.io/rafaelvitoadrian/akunkeuangan-service-rust`. GitLab CI can still
publish to its own registry.
GitHub Actions can also deploy to Railway after all checks pass; see the
[Railway CI/CD setup guide](docs/RAILWAY.md).

A Rust financial HTTP API using PostgreSQL, intended to preserve an existing
Java service's request and response formats so clients can migrate without
changing their API payloads. The default runtime does not require Python,
Java, Oracle Instant Client or a JMS broker.

The service implements accounts, categories, transactions, users, roles and
permission profiles; startup PostgreSQL schema migration; auth and validation;
master/revision lifecycle behavior; request logs and readiness health checks.
Large transaction lists batch related records and support negotiated gzip
without changing JSON fields. Lists also accept optional filters, sorting and
pagination: [docs/LIST-QUERY.md](docs/LIST-QUERY.md). Data changes and logins
are recorded in a searchable audit trail: [docs/AUDIT.md](docs/AUDIT.md). Metrics
and warnings can optionally go to Grafana: [docs/GRAFANA.md](docs/GRAFANA.md). JMS
and settlement are deferred.

## Run with Docker Compose

Requirements: Docker Engine/Desktop and Docker Compose v2.
Step-by-step server installation, HTTPS, backups and moving data from Railway
(in Indonesian): [docs/DOCKER.md](docs/DOCKER.md).

```powershell
Copy-Item .env.opensource.example .env.opensource
# Edit .env.opensource: set POSTGRES_PASSWORD and POSTGRES_APP_PASSWORD to two
# different secrets. The API only receives the second one.
# Optional first login: POSTGRES_BOOTSTRAP_USER=email|password
docker compose --project-name akunkeuangan --env-file .env.opensource -f compose.latest.yaml up -d
```

Do not deploy version **1.0.0** or `compose.1.0.0.yaml`. It predates the
ownership and permission checks added in 1.0.1. Replace running 1.0.0
instances, then review accounts, roles and password changes made on them.

The database
is local to the Compose network and is not exposed on the host. Data lives
in a named volume; do not use `down -v` unless you intend to delete it.
`latest` follows default-branch/release publication. Version tags are pinned;
their immutability must be enforced in registry policy. Back up PostgreSQL
before upgrades; downgrading an image does not undo schema migrations.
Images without the `migrate` command do not work with these Compose files.

API: http://localhost:9091; readiness: http://localhost:9091/health/ready.
Compose listens on 127.0.0.1 only, because the API itself has no TLS. To serve
other hosts, use a TLS reverse proxy on this machine or set `HOST_BIND`.

```powershell
docker compose --project-name akunkeuangan --env-file .env.opensource -f compose.latest.yaml logs -f akunkeuangan-rs
```

Remove first-user/admin bootstrap variables after provisioning. Credentials
belong in local env files or hosting secrets. Set AKUN_IMAGE_TAG to stay on one
version and AKUN_IMAGE_REGISTRY for your
own registry path if publishing a new project or fork. Source and registry
visibility are separate hosting settings.

## Run from source

Use the Rust toolchain compatible with Cargo.lock (CI pins Rust 1.99.1).
Windows native builds require MSVC Build Tools and the Windows SDK.

```powershell
Copy-Item .env.postgres.example .env.postgres
# Configure your own PostgreSQL DATABASE_URL and DATABASE_PASSWORD.
cargo run --locked -- --env-file .env.postgres
```

Migrations run before HTTP startup, only for PostgreSQL. Oracle remains an
optional legacy feature; the public runtime does not install Oracle libraries.
Login uses form/query parameters, matching the legacy client:

```powershell
Invoke-RestMethod -Method Post -Uri http://localhost:9091/api/v1/user/loginv2 `
  -ContentType application/x-www-form-urlencoded `
  -Body @{email='your-user'; password='your-password'}
```

## Tests and project scope

```sh
cargo test --locked --no-default-features --features postgres
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for disposable DB tests and image smoke
tests. Public contract fixtures contain synthetic data preserving field
structure; private runtime captures are excluded. Existing compatibility
tests do not prove every possible client or external integration is identical.

Legacy credential DTO fields and the JWT signing key (`JWT_SIGNING_KEY`) require
review before public exposure; see [SECURITY.md](SECURITY.md).

Release steps: [docs/OPEN-SOURCE-RELEASE.md](docs/OPEN-SOURCE-RELEASE.md).
Changes: [CHANGELOG.md](CHANGELOG.md). Dependencies: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
