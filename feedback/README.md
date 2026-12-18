# humle-feedback

A tiny HTTP service (std only, no framework) that collects improvement suggestions for
humle. Agents send them with `humle feedback "..."` (see the skill's "Feedback" section),
or by hand: `curl -sS https://humle.brbb.dk/api/feedback -d '{"kind":"idea","text":"..."}'`.

- `POST /api/feedback`: JSON `{text (10-4000 chars), kind (idea|bug|missing|docs|other), command?, version?, os?}`;
  unknown fields are dropped. 201 on success.
- `GET /api/feedback`: plain-text instructions, for an agent that finds the URL.
- `GET /api/feedback/health`: `ok`.
- Limits: 16 KiB bodies, 30 suggestions per client per hour, 2000 a day in all.
- Stored: one JSON line per suggestion (`t`, `kind`, `text`, `command`, `version`, `os`). Client
  addresses are kept in memory for the rate limit only.

```sh
cargo run -p humle-feedback -- serve --addr 127.0.0.1:6010 --file feedback.jsonl
cargo run -p humle-feedback -- list --file feedback.jsonl --last 20
feedback/deploy/deploy.sh [host]    # build (musl, container), install the systemd unit, start
```

On the server it runs as `humle-feedback.service` behind the `location /api/feedback` in
`website/deploy/humle.brbb.dk.conf`. Read what came in:
`sudo humle-feedback list --file /var/lib/humle-feedback/feedback.jsonl`.
