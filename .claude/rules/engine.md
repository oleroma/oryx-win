---
paths:
  - "engine/**"
---

# engine/

A copy of the shared engine from `oleroma/modules` (`engine/rust`), at the commit in `engine/ENGINE_VERSION`. Don't edit anything here, not even to fix a build. When a feature needs an engine change, tell Olex: it's made in modules, released, and comes back through the "Engine <version>" PR (`.agents/docs/modules.md`). Oryx-specific code that uses the engine goes in `src/`.
