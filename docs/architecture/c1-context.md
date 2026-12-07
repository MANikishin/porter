# C1 · Context

**Updated:** 2026-12-05 · v2

Porter as one box: who uses it and what it talks to.

```mermaid
flowchart TB
  dev["<b>Developer</b><br/>[Person]<br/>Runs several projects locally,<br/>starts and stops services, edits the registry"]
  agent["<b>AI coding agent</b><br/>[Person-like actor]<br/>Books and releases ports through the CLI,<br/>following the agent skill"]

  porter["<b>Porter</b><br/>[System]<br/>Keeps the port registry, shows what listens,<br/>starts and stops dev services, streams their logs"]

  registry[("<b>Port registry</b><br/>[YAML file]<br/>Projects, port blocks, activities, services")]
  os["<b>Operating system</b><br/>[External system: macOS, Linux, Windows]<br/>Socket and process tables, signals,<br/>launchd · systemd --user · Task Scheduler"]
  docker["<b>Docker</b><br/>[External system]<br/>Engine API, compose services"]
  services["<b>Dev services</b><br/>[External systems]<br/>The user's dev servers, databases, tunnels"]
  browser["<b>Browser</b><br/>[External system]<br/>Shows the Porter panel, opens services"]

  dev -- "porter CLI" --> porter
  dev -- "edits by hand" --> registry
  dev -- "uses the panel" --> browser
  agent -- "porter book / add / release / check" --> porter
  browser -- "HTTP on loopback" --> porter
  porter -- "reads; writes through one locked writer" --> registry
  porter -- "reads sockets and processes, signals processes, installs autostart" --> os
  porter -- "events, containers, stop, compose up -d" --> docker
  porter -- "spawns, stops, collects output" --> services

  classDef ext fill:#eee,stroke:#888,color:#333
  class dev,agent,os,docker,services,browser ext
```

| Element | Relation to Porter |
|---|---|
| Developer | Runs the `porter` CLI, uses the panel in a browser, may edit the registry by hand |
| AI coding agent | Books ports, adds services and releases activities through the CLI, as the agent skill `skills/porter/SKILL.md` describes; the registry stays readable by agents and people (see [c4-code.md](c4-code.md)) |
| Port registry | The single source of truth for bookings and start commands. Porter writes it only through one writer that keeps comments and formatting outside the touched node; the daemon never writes it except for an edit the user made in the panel |
| Operating system | Source of "what listens on which port" and "which process is that", read in-process; target of start/stop signals; its service manager starts the daemon at login |
| Docker | Source of containers and their published ports through the Engine API; target of start/stop for services of kind `docker` |
| Dev services | Processes Porter starts on request; their output goes to log files Porter owns |
| Browser | Hosts the panel, which can be installed as a standalone app window |

There is no network service, account or telemetry: everything happens on the user's computer, on `127.0.0.1`.
