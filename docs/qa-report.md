# Layer8 QA report

Date: 2026-12-24  
Scope: `main` after PR #2 (first-run `/setup` and master-data seeders)  
Environment: local PostgreSQL, fresh migrate + seed, app at `http://127.0.0.1:8000`  
Not in scope: production data, deploys, live Hostinger/Cloudflare/SSH/Telegram

## Summary

The first-run flow, login, master seed, inventory CRUD, traces, topology, problems, renewals, and project scoping all work on a fresh install. Existing automated checks passed before fixes: `cargo test`, `cargo clippy --all-targets -- -D warnings`, `npm run types:check`, and `npm run check`.

This pass found validation and UI bugs. Clear, low-risk ones are fixed in this branch. The rest stay open because they need a product decision or a riskier change.

## Findings

| ID | Area | Severity | Status | Steps to reproduce | Expected | Actual |
| --- | --- | --- | --- | --- | --- | --- |
| QA-01 | Domains | High | Fixed | Log in, `POST /domains` with `exa mple.com`, `example.com.`, `-example.com`, `example.com/path`, or `contoh-ünicode.com`. | Reject names that are not a hostname. | Names were stored. `RegistrableDomain` accepted them because `HostName` was missing. |
| QA-02 | Setup | Medium | Fixed | Create the first account, then open `/setup`. | App 404 page. | Plain framework page: `404 Not Found`, `lang="en"`. `require_setup` aborted before Inertia middleware ran. |
| QA-03 | Errors | Low | Fixed | Open `/nope` or another missing URL. | Indonesian copy. | Inertia error page showed English `Not Found`. |
| QA-04 | Topology | Low | Fixed | Open `/topology` with inventory example data. | Indonesian edge labels. | Dashed database edges were labelled `binds_to`. |
| QA-05 | Copy | Low | Fixed | Look at the sidebar, Kebijakan page, and Pengaturan. | Indonesian label. | The policy entity was labelled `Policy`. |
| QA-06 | Seeding | Medium | Fixed | Run `db:seed inventory` twice. | Second run is a no-op. | Second run failed on `ips_address_unique`. |
| QA-07 | Settings | Low | Fixed | Add a compute kind labelled `日本語`. | Reject a label that cannot become an ASCII slug. | Kind `日本語` was stored and appeared in the Fungsi picker. |
| QA-08 | Topology | Medium | Open | Open `/topology` at 1280 or 1440 with the example inventory. | Readable default zoom. | The graph is fitted into a thin strip; labels are about 5–6 px until zoomed. Screenshot: topology at 1280. |
| QA-09 | Auth / UI | Low | Open | Log out, then press Back. Or log in, then press Back. | Stay on the post-logout login page, or skip the stale login form. | Back can show a cached authenticated page or the login form. Reload restores the real session state. |
| QA-10 | Relations | Medium | Open | Create two servers and set each `runs_on` the other. | Reject the cycle, or document that it is allowed. | The cycle is stored. Topology still renders. |
| QA-11 | Hop rules | Low | Open | Create a hop rule with neither target hop nor target workload. | Decide whether an incomplete rule is allowed. | The rule is saved. Traces can later report an incomplete path. |
| QA-12 | Inventory | Low | Open | Open an inventory list with many rows. | Pagination, or an explicit decision that client-side lists are enough. | Lists load every row and filter in the browser. No server pagination. |
| QA-13 | Setup | Low | Open | Submit setup with mismatched passwords, or with every field empty. | Confirmation error on **Ulangi password**; empty confirm field flagged. | Mismatch is reported on **Password**. Empty submit flags Nama, Email, and Password only. |
| QA-14 | Inventory UI | Low | Open | Open a domain panel. Compare empty fields. | Empty values consistently say **Belum diketahui**, or stay blank by design. | Some empty fields are blank (`Pemilik akun`, `Cara perpanjang`, `Hosting`) while others say **Belum diketahui**. |
| QA-15 | Inventory UI | Low | Open | Open a row panel at 1280 width. | Table remains usable beside the panel. | Columns behind the panel are clipped. |
| QA-16 | Topology | Low | Open | Open topology with no subdomains, with scope **Semua**. | Empty copy that does not mention a project. | Empty state says `Tidak ada subdomain di project ini.` |
| QA-17 | Subdomains | Low | Open | Open `/subdomains` with no monitors configured. | Hide **Kondisi**, or show a clear empty/unknown state. | The **Kondisi** column is present and blank for every row. |
| QA-18 | API | Low | Open | `POST /clients` with malformed JSON and `Accept: application/json`. | JSON 400. | HTML 400 page. Status is 400, not 500. |
| QA-19 | Listeners | Low | Open | Submit listener port `65536`. | Message that matches the real rule (`1..=65535`). | Rejected, but the message says the port must be between 0 and 65535. Port `0` is also rejected. |
| QA-20 | Setup / Login | Low | Open | Look at setup and login labels. | Comfortable contrast. | Labels and helper text are small and light grey. Layout itself is fine at 1280 and 1440. |

## What was exercised

### First run and auth

- Empty database with no users redirects `/`, `/login`, `/subdomains`, `/topology`, `/domains`, and `/settings/edit` to `/setup`.
- Setup validation: empty fields, bad email, password mismatch, password shorter than 8, name longer than 255, unicode name.
- Successful setup creates one user, lowercases the email, and signs in.
- After setup, `GET` and `POST /setup` return 404. A second submit cannot create another account.
- Login with a wrong password shows `Email atau password salah.` Correct login, logout, refresh, and logged-out redirects work.
- Deleting session rows forces login again.
- Direct URL access while logged out redirects to `/login`.

### Seeding

- `db:seed` on an empty database creates master kinds, environments, templates, and settings, and no users. Running it again does not duplicate those rows.
- Master kinds and environments appear in forms and Pengaturan: Production, Staging, Development, plus compute/data-store/provider kinds.
- `db:seed inventory` works on top of master data. After QA-06, a second run succeeds and does not duplicate `example.net`.

### Inventory CRUD

Covered create, edit, list, and delete for domains, subdomains, DNS records, networks, IPs, hops, listeners, hop rules, certificates, compute nodes, apps, deployments, workloads, data stores, data resources, external services, policies, providers, subscriptions, clients, projects, environments, teams, and people.

Also checked:

- Required names, duplicates (domain, subdomain, IP, environment), 255/256 character names, unicode, special characters, SQL-looking strings.
- IP, CIDR, port, hostname, currency, and date validation, including restore-test dates in the future and invalid expiry dates. Past domain expiry is accepted and shows as expired.
- Delete without `force` keeps items that are still in use. Environment delete is restricted while a deployment exists. Force-deleting a client also removes its projects.
- Empty states, search, lifecycle filter, problem filter, and sort on inventory pages.
- XSS payload `<script>alert(1)</script>` is stored and rendered as text. No script ran.

### Relations and derived views

- Invalid relation pairs and self-`runs_on` are rejected.
- Duplicate exclusive links are replaced rather than stored twice.
- CNAME loops and hop loops are detected in traces and listed as path problems.
- Topology loads for empty-enough and seeded data, a focused hostname, CNAME loops, hop loops, and a `runs_on` cycle.
- Masalah, Segera habis, project costs, and the client/project scope switcher work with the example inventory.
- Unauthenticated `/api/topology` returns 401. Missing IDs return 404. Secrets in notes are rejected.

### Automated checks

| Check | Result |
| --- | --- |
| `cargo test` | Pass |
| `cargo clippy --all-targets -- -D warnings` | Pass |
| `cargo fmt --check` | Pass |
| `npm run types:check` | Pass |
| `npm run check` | Pass |
| `npm run build` | Pass, with the existing large-chunk warning |

## Fixes in this branch

- Domain names now use the same hostname rule as subdomains.
- Locked `/setup` 404s go through the Inertia error page.
- Error pages use Indonesian status text.
- Topology database edges say `memakai data`.
- Policy is labelled **Kebijakan**.
- The inventory example seeder skips itself when `example.net` already exists.
- Kind labels must slug to ASCII letters, digits, or underscores.

Regression coverage: `tests/inventory.rs`, `tests/setup.rs`, `tests/seeding.rs`, topology snapshot and assertions.

## Open items that need a decision

- Default topology zoom (QA-08).
- Whether `runs_on` cycles should be illegal (QA-10).
- Whether hop rules may omit a target (QA-11).
- Whether inventory lists need pagination (QA-12).
- Browser Back cache after login/logout (QA-09). Inertia already clears history on logout; the leftover page looks like bfcache.

Existing invalid domain rows created before QA-01 are still in a QA database until they are edited or deleted. New writes are rejected.
