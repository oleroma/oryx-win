---
paths:
  - "src/win/**"
---

# src/win/

The Windows-only app (GPUI windows, WebView2 popup, Win32 calls, GPU goo shader `goo.hlsl`). It compiles only for Windows: from the cloud, check it with the `windows-check` skill. Its own tests run in the full checks (`cargo test --release --bins`), not in the quick tests. Agents never start Oryx on the PC; Olex tests the running app.
