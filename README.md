<p align="center">
  <img src="assets/logo.png" width="112" alt="AC Server Launcher Logo" />
</p>

# AC Server Launcher

Lightweight native Rust (`eframe`/`egui`) launcher for creating and hosting **Assetto Corsa** and **AssettoServer** servers with **AI traffic**, **Shutoko Revival Project (SRP) exclusive mix with weaving street racers**, **Content Manager-style Drag & Drop mod installation**, traffic presets up to **3000 cars (Low-AI Smart Stream)**, and **No Hesi / Photo Mode** rules.

## Key Features

- **1-Click Automatic Downloads**:
  - Downloads and extracts the latest `AssettoServer.exe` release from GitHub directly into the server folder.
  - Installs `.NET 8.0` runtime (both base & ASP.NET Core) via `winget` if missing.
  - Automatically syncs lightweight track files (`ai/`, `data/`, `surfaces.ini`) and selected car `data.acd` files for instant traffic startup.
  - Downloads any mod, car pack, or AI spline directly from a URL.
- **Drag & Drop Mod Installer (Content Manager style)**:
  - Drop `.zip`, `.7z`, `.rar`, `.ai`/`.aip`, `traffic.json`, or extracted folders directly onto the launcher window.
  - Automatically detects cars (`content/cars`), tracks (`content/tracks`), AI traffic splines, CSP (`extension/`), apps (`apps/`), and `AssettoServer.exe`.
- **Shutoko Traffic + Weaving Street Racers (SRP)**:
  - Strict preset requiring an installed SRP Traffic Pack (no silent Kunos fallback).
  - Every spawned car gets a different skin + randomized CSP color (`/ABAH`).
  - Weighted rarity: passenger cars common, taxis uncommon, trucks & buses rare in right/middle lanes (`MaxOverbooking: 1`).
  - Toggleable **Street Racers plugin (`StreetRacersPlugin.dll`)**: solo or 3-5 car crew of tuned JDM/SRP cars that **actively weave between lanes around traffic**, stay near your pace, and **respawn behind you** if left behind.
- **No Hesi Rules & Photo Mode**:
  - Zero penalties, `LIMIT_LOCK_CONTROLS_TIME = 0`, no 80 km/h pit limiter, wrong way allowed, soft collisions, color change anywhere, F7 Free Cam, and Overtake HUD opt-in only (off by default).
- **Classic Windows Setup Installer**:
  - Built with **NSIS** as a standard native Windows Setup Wizard (`dist/AC-Server-Launcher-Setup.exe`) with Start Menu & Desktop shortcuts, Add/Remove Programs registration, and `Uninstall.exe`.

## Deliverables (after build)

- `dist/AC-Server-Launcher-Setup.exe` — Standard Windows Setup Wizard (single file).
- `dist/ac-server-launcher.exe` — Portable launcher executable.
