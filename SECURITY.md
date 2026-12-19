# Security reporting

Version 1.0.x is the current release line. No support SLA is offered.
Report vulnerabilities privately using the hosting platform's confidential
issue/security advisory feature. If it is unavailable, ask the maintainer
for a private reporting channel without posting exploit details or secrets.

Do not include production credentials, financial records, password hashes,
access tokens or database dumps in public issues or merge requests.

The PostgreSQL service keeps the legacy user response keys `password`,
`pwdHash` and `salt` with null values. New passwords use Argon2id for both login routes.
Existing legacy credentials remain readable until a password change.
Historical revisions may retain earlier hashes. Do not roll back to
a binary without Argon2id support after setting new passwords. Use HTTPS and send login fields via a
form body to keep credentials out of URL logs. Login requests share a fixed 60-second window per process with 10 attempts per email and 300 overall. Supplement this at the gateway and allow only trusted frontend origins. JWT keys rotate at
startup, so run one replica and sign in again after each deployment.
Password changes alone do not immediately expire existing JWTs. Deactivated
and deleted users lose access on their next authenticated request.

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
  Users can change their own password. Upload also requires a configured
  role header. Files in the default container directory are ephemeral.
- GET `/admin` checks administrator access using the existing JSON keys.
  Unsupported mutations return 405. The integration endpoint reports a
  count only. External JMS delivery is outside this implementation.

Use PostgreSQL in production. Memory fixtures and Oracle are outside the
scope of these PostgreSQL checks. Keep database backups and test restores.
