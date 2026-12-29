# Starling FPS Boost 0.1.0

Client-only Android FPS booster and Safe Chunks helper for **Starling v0.9.2** (`4dd63858a1eba1ab8d52d0f5d8912eeff2ea14ef`, `arm64-v8a`).

## Features
- **Presets** (Options → Mods → Starling FPS Boost, or `/fps`):
  - **Balanced** (default): keeps sharp visuals, enables `Hollow` leaf culling, async entity & particle culling, cave culling, all 7 static block-entity caches, and disables dynamic lights.
  - **Max FPS**: adds `Solid` leaf culling, opaque ice, pauses animated textures, turns off fog/weather/clouds (session only), hides block-break particles, smooths chunk upload bursts (`2`/frame, `512 KiB`), and optionally lowers render scale.
  - **Safe Chunks**: workaround mode for sky/chunk corruption when raising render distance (`gpu_culling = Off`, `translucent_batching = false`, conservative chunk upload limits, pauses animated textures).
  - **Off / Reset**: restores your original graphics settings snapshot.
- **Lift 60 FPS cap**: lets your own Max Framerate apply instead of Starling's silent mobile 60 FPS cap (never lowers Battery Mode, idle throttles, minimized windows, or skipped frames).
- **Live FPS bar** (`/fps hud on`): compact action-bar readout showing FPS, frame ms, render distance, and resolution scale.
- **In-game touch buttons** (`/fps`): one-tap buttons for `[Balanced]`, `[Max FPS]`, `[Safe Chunks]`, `[Reset]`, `[Sky Off]`, `[Sky On]`, `[Fog Off]`, `[HUD]`, and `[Sky Fix]`.
