# Asset Transfer — Design

Date: 2026-08-11
Status: Approved (pending spec review)

## Goal

Add a `cfxportal transfer` command that transfers a granted asset to another
portal user, and cancels a pending transfer. This is the tool's first
mutating command; everything else stays read-only.

Transfers on portal.cfx.re are offer-based: the owner initiates, the
transfer sits pending until the recipient accepts, and the owner can cancel
it before acceptance.

## Phase 1 — Endpoint discovery (Claude in Chrome)

The transfer endpoints are undocumented, so before writing any Rust we
discover them by driving the user's logged-in Chrome session:

1. Navigate to the granted-assets page on portal.cfx.re.
2. On a user-chosen sacrificial transferable asset, initiate a transfer to
   the user's second account `patexpt`.
3. Capture via network inspection:
   - any **recipient lookup/validation** request the dialog makes
     (username → user ID resolution),
   - the **initiate transfer** request (URL, method, payload, response).
4. Cancel the pending transfer through the UI and capture the **cancel**
   request the same way.

Outcome: nothing is permanently transferred, and we have the exact request
shapes recorded in this spec's companion notes / directly in `api.rs` doc
comments.

## Phase 2 — Rust implementation

### `src/api.rs`

Following the existing thin-client style (blocking reqwest, `Result<_, String>`):

- `transfer_grant(client, grant_id, recipient…)` — initiate a transfer.
- `cancel_transfer(client, …)` — cancel a pending transfer.
- A recipient-resolution helper if the API takes a user ID rather than a
  username.

Exact signatures/payloads come from Phase 1. Doc comments record the
discovered endpoints, as the module header promises.

### `src/main.rs`

New subcommand:

```
cfxportal transfer <asset> <user>        # initiate
cfxportal transfer <asset> --cancel      # cancel pending
```

- `<asset>` resolves by grant ID or partial case-insensitive name, same as
  `download`, **but ambiguous name matches are refused** (list the matches
  and exit non-zero) — never transfer more than exactly one intended asset.
- Grants with `transferable: false` are rejected with a clear error (the
  existing `#[allow(dead_code)]` on that field goes away).
- Interactive confirmation `Transfer '<name>' to <user>? [y/N]` before
  initiating; `--yes` skips it. Cancel also confirms (cheaper action, same
  prompt pattern) and honors `--yes`.
- `<user>` is required unless `--cancel` is given; `--cancel` plus a user
  argument is an error.

### Error handling

On 4xx responses, surface the portal's error body (message field if JSON,
raw body otherwise) instead of a bare status code — recipients not found,
non-transferable assets, and "no pending transfer" should read clearly.

### Tests

- Unit tests: asset match/refusal logic (unique ID, unique name, ambiguous
  name refused, non-transferable refused), arg validation.
- Integration tests: extend the existing `CFXPM_API_BASE` mock-server
  pattern (`tests/`) with the transfer and cancel endpoints, asserting
  request shape and error-body surfacing.

### Docs

README: add transfer/cancel usage examples; amend the "this tool only ever
reads" note to state that `transfer` is the one command that modifies
portal state.

## Out of scope

- Transferring ownership of created/published assets.
- Listing/accepting incoming transfers.
- A `--transferable-only` filter on `list` (may reuse the field later).
