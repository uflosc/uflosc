---
title: API
nav_order: 5
---

# The API

uflosc serves its API on the device itself: `uflosc serve` listens on `http://127.0.0.1:18110`, the web
app at `/`, the API under `/api/v1`. Requests and answers are JSON; an error is `{"error": "…"}` with a fitting
status.

The full description in OpenAPI is [`api/openapi.json`](https://github.com/uflosc/uflosc/blob/main/api/openapi.json)
– generated from the code by `uflosc openapi`, and checked by CI to match it. A running server gives the same at
`/api/v1/openapi.json`.

A request that changes something carries the header `kernoid-csrf` (any value); a page of another site cannot send it.
Who may do what: [The server](server.md).

| Method | Path | What | Role |
|---|---|---|---|
| GET | `/api/v1/cloud` | the whole cloud: networks, machines, hosts, guests, places in the designer, and who asks | viewer |
| GET | `/api/v1/history` | the latest 100 changes, who made them and when | viewer |
| POST, PUT, DELETE | `/api/v1/networks[/{id}]` | a network: `{"name": "inside", "cidr": "10.10.0.0/24"}` – without `cidr` the next free one | operator |
| POST, PUT, DELETE | `/api/v1/vms[/{id}]` | a planned machine; it gets a free address in each of its `networks` and keeps it | operator |
| PUT | `/api/v1/places/{id}` | where something is drawn: `{"x": 48, "y": 200}` | operator |
| POST, PUT, DELETE | `/api/v1/hosts[/{id}]` | a host | admin |
| POST | `/api/v1/invites` | an invite for one agent: `{"vm": "<id>", "hours": 1}`, both optional | admin |
| PUT, DELETE | `/api/v1/guests/{id}` | which machine a guest is: `{"vm": "<id>"}`; DELETE puts it out | admin |

The paths under `/api/v1/agent/` are for uflosc's own agents and may change: [The agent](agent.md).
