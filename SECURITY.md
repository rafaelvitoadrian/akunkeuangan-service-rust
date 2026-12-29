# Security reporting

Version 1.0.1 or later is supported. Version 1.0.0 lacks ownership and
permission checks and must not be deployed. No support SLA is offered.
Report vulnerabilities privately using the hosting platform's confidential
issue/security advisory feature. If it is unavailable, ask the maintainer
for a private reporting channel without posting exploit details or secrets.

Do not include production credentials, financial records, password hashes,
access tokens or database dumps in public issues or merge requests.

The PostgreSQL service keeps the legacy user response keys `password`,
`pwdHash` and `salt` with null values. New passwords use Argon2id for both login routes.
New passwords need at least 12 characters; shorter ones return 400. Existing
shorter passwords still work for login until they are changed.
On the first verified legacy login, PostgreSQL upgrades the master and
its current effective revision to Argon2id in a single transaction.
A stale concurrent login must retry. Dormant accounts require login
or an administrator-assisted password reset to complete migration.
Historical revisions may retain earlier hashes. Do not roll back to
a binary without Argon2id support after setting new passwords. Use HTTPS and send login fields via a
form body to keep credentials out of URL logs. Login requests share a fixed 60-second window per process with 10 attempts per email and 300 overall. Without a client address, one anonymous client can use up the overall limit.
If a trusted proxy always overwrites a client address header, set `LOGIN_CLIENT_IP_HEADER` to its name (for example `x-real-ip`)
to add a limit of 30 attempts per client. The value must be an address without a port; anything else keeps only the overall limit. Supplement this at the gateway and allow only trusted frontend origins. Set
`JWT_SIGNING_KEY` to at least 64 random characters (`openssl rand -hex 64`) to
keep sessions valid across restarts and to run more than one replica. Store it
as a secret and use a different key per environment: whoever holds it can forge
sessions. Changing it signs everyone out. Without it the key is random at every
startup, so run one replica and sign in again after each deployment. Login
limits are counted per process and multiply with the number of replicas.
Password, activation and identity changes rotate the PostgreSQL session
generation at commit. All prior tokens fail on the next protected request.
Already running requests may finish. HTTP JSON fields are unchanged.
POST `/api/v1/user/logout` does the same for the signed-in user, so it ends the
sessions on all of their devices.
The JWT header carries a signed session identifier in `kid`. The server
always verifies with its own key, never one named by the token.

## PostgreSQL API behavior

- DELETE `/api/v1/akunkeuangan/{id}`, `/api/v1/category/{id}` and
  `/api/v1/transaksikeuangan/{id}` archive records owned by the signed-in
  user. No request body is required. Success returns HTTP 200 and JSON
  `true`. Missing or inaccessible records return 404. Active dependencies
  return 409. Archive transactions before categories and accounts.
- DELETE `/api/v2/user/{id}` accepts a master user ID. An administrator
  cannot remove their own account or a user with unarchived accounts.
  Pending revisions retain their lifecycle restrictions. Deleted users
  retain their data and email reservation.
- Both role DELETE paths accept the existing `identUserRole` form or
  query parameter and return an empty 200 response. Internal and referenced
  roles return 409. Deactivating a profile preserves its role links.
- UserAccount level 4 is required for user administration, role/profile
  writes, global audit and integration reads, GET `/admin` and file upload.
  Users can change their own password. A `currentPassword` field is verified
  when sent; set `REQUIRE_CURRENT_PASSWORD=true` to make it mandatory once
  the frontend sends it (any value except `false` or empty enables it). Own
  password changes share the login limit per email (429). Upload also requires a configured
  role header. Files are ephemeral unless `/app/uploads` is a volume, as in Compose.
- Changing accounts, categories or transactions, including DELETE, requires level 3
  (Initiate) on `AkunKeuangan`, `Category` or `Transaction`; otherwise 406. These
  levels never open another user's data. Lists and reports of own data need no level.
- GET `/admin` checks administrator access using the existing JSON keys.
  Unsupported mutations return 405. The integration endpoint reports a
  count only. External JMS delivery is outside this implementation.

Use PostgreSQL in production. The memory and Oracle backends do not enforce
`UserAccount` permissions: any signed-in user can call administrator endpoints.
They are outside the scope of these PostgreSQL checks and listen on 127.0.0.1 only,
unless `ALLOW_UNCHECKED_BACKEND=true`. Keep database backups and test restores.

## Database role

The service does not need to own its tables. Run `akunkeuangan_service migrate`
with the owner's credentials plus `POSTGRES_APP_USER` and `POSTGRES_APP_PASSWORD`,
then start the service as that role with `POSTGRES_AUTO_MIGRATE=false`. The role
can read and change rows, but not the schema, the migration history or existing
audit entries. The Compose files do this. Run `migrate` again after every upgrade.

## OWASP Top 10 (2025) control review

Scope covers the Rust PostgreSQL server, migrations, Dockerfile and GitHub
Actions. Evidence comes from code review, automated tests and package
advisories. Production data and live attack simulations are out of scope.
See [OWASP](https://owasp.org/Top10/2025/en/).

| Category | Evidence and operational follow-up |
| --- | --- |
| A01 Broken Access Control | Protected routes require a current session. Ownership, role checks and cross-user denials are tested in `tests/postgres_repository.rs`. Review actual admin grants separately. |
| A02 Security Misconfiguration | Non-root runtime, explicit CORS origins and security headers. Restrict bootstrap variables to initial provisioning. Verify TLS and allowed origins on the live gateway. |
| A03 Software Supply Chain Failures | Locked Cargo builds, RustSec and Trivy OS checks in CI. Review upstream releases and rerun CI after new advisories. |
| A04 Cryptographic Failures | Argon2id migration and signed, expiring HS512 tokens. Review retention of historical revisions and backups. Verify TLS certificate policy for the database connection. |
| A05 Injection | PostgreSQL values use SQLx binds. Dynamic SQL identifiers come from application code. Keep external values out of SQL templates. |
| A06 Insecure Design | Transactional ownership checks and archive conflicts protect related records. Login budgets are per process. Set separate edge limits for client traffic. |
| A07 Authentication Failures | Login versions share limits and password storage. Tests assert token rejection after a password change, including admin reset. Track accounts awaiting migration. |
| A08 Software or Data Integrity Failures | Pinned CI actions and scanner checksums, SQLx migration checksum tests. Railway builds from source again, so CI does not attest the final deployed digest. |
| A09 Security Logging and Alerting Failures | Request ID, route template, status, duration and denial logs. Keep raw credentials and query strings out of proxy logs. Operational alert delivery still needs verification. |
| A10 Mishandling of Exceptional Conditions | Readiness fails closed on DB failure. Authorization errors deny access. Integration tests exercise rollback, invalid inputs and resource conflicts. |

Run `sh scripts/scan-runtime.sh IMAGE` on Linux x86_64 after building the
runtime. It records OS results in an ignored JSON file and blocks fixed
HIGH/CRITICAL findings. Review remaining findings even when CI passes.
