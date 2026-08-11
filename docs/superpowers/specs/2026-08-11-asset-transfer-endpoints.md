# Asset Transfer — Captured Endpoint Shapes

Captured 2026-08-11 by driving a logged-in portal.cfx.re session in Chrome
(UI network inspection + console fetch probes). Base URL:
`https://portal-api.cfx.re/v1`. Auth: session cookie only, same as every
other endpoint this tool uses.

## Initiate a transfer

```
POST /v1/asset-grants/{grant_id}/transfer
Content-Type: application/json

{"username": "patexpt"}
```

- **200** with body `{}` on success. Note: NOT under `/me/`.
- The recipient is a cfx.re username, matched case-insensitively
  (`patexpt` resolved to `PatexPT`). No separate lookup/validation call
  exists — the portal UI submits the raw username directly.
- **404** `{"error":"No account found with username '<name>'. Please check and try again."}`
  for an unknown recipient.
- Side effect: the portal emails the *sender* a confirmation link; the
  transfer only proceeds to the recipient after that link is clicked
  ("We sent you an email asking to confirm the transfer"). Until
  confirmed (and presumably until accepted), it is cancellable.

## Detecting a pending transfer

While a transfer is pending, the grant's entry in
`GET /v1/me/asset-grants` gains a `grant_transfer` object (absent
otherwise):

```json
{
  "grant_id": 27473416,
  "transferable": true,
  "grant_transfer": {
    "id": 2991955,
    "is_confirmed": false,
    "to_user_id": 1925765,
    "to_username": "PatexPT"
  },
  ...
}
```

`grant_transfer.id` is the transfer ID needed for cancel. There is no
working standalone listing endpoint: `GET /v1/me/pending-transfers`
returns 404 (despite the UI having a "Pending Transfers" tab — that tab
presumably shows *incoming* transfers via some other mechanism, or the
endpoint takes parameters we didn't capture).

## Cancel a pending transfer

```
POST /v1/asset-grant-transfers/{transfer_id}/cancel
```

- **200** with body `{}` on success; the grant's `grant_transfer`
  disappears and the asset is back to normal.
- **404** `{"error":"grant transfer not found"}` if the ID is wrong or
  the transfer was already cancelled/completed.
- Note the resource name: `asset-grant-transfers`, and it takes the
  *transfer* ID (from `grant_transfer.id`), not the grant ID.

## Error shape

4xx errors return JSON `{"error": "<human-readable message>"}`.

## UI selection behaviour (for reference)

- TRANSFER button: enabled only when the selected grant has no pending
  transfer; CANCEL TRANSFER: enabled only when it has one.
- The UI warns "All asset transfers are irreversible and cannot be
  undone" — that applies to *completed* transfers; pending ones are
  cancellable as captured above.
