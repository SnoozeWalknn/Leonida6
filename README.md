# Leonida 6

![Platform](https://img.shields.io/badge/platform-Windows%20x64-0078D6?style=flat-square)
![Graphics](https://img.shields.io/badge/graphics-Direct3D%2012-107C10?style=flat-square)
![Language](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri-DEA584?style=flat-square)
![License](https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square)

**Leonida 6** is a standalone Windows x64 Direct3D 12 compatibility runtime, and graphics/fidelity layer designed for high frame rates, clean frame pacing, and full PC control.

> **Note:** This repository and its releases contain **no original game files, game executables, game assets, saves, shader caches, or proprietary SDK binaries.** Supply your own copy of the title.

---

## Highlights

### F10 In-Game Settings Menu
Press **`F10`** anytime in-game to open the live overlay menu:

- **Graphics & Fidelity:** Window mode (Borderless, Windowed, or Fullscreen), frame-rate cap, upscaler mode (FSR / DLSS / XeSS), sharpening, ray-tracing & shadow quality, LOD/texture streaming quality, and ultrawide framing.
- **Picture and HDR & FX:** Live first-person / third-person FOV sliders (`F7` camera toggle, `F8` vehicle camera auto-center), motion blur, gamma, HDR picture settings, and Rain Fix.
- **Auto Perf Alerts (`F11`):** A live limiter advisor that tells you what is holding the frame rate back.

---

### 8 GB / Low-VRAM Cards
- Releases idle DLSS Super Resolution memory under Ray Reconstruction on GPUs with 10 GiB or less.
- GPU memory guards and pressure-gated VRAM alerts with context-aware hints.
- Launcher VRAM fit bar with warning badges and one-click **Trim-to-fit / Undo**.

---

### Graphics, Performance & Engine Enhancements
- **16× Anisotropic Filtering (`LARP_ANISO=16`):** Automatically upgrades trilinear samplers while preserving comparison, reduction, point, and flat-LOD samplers.
- **Low-Latency & Smooth Pacing:** AMD Anti-Lag 2 support (auto-yields during Frame Generation), even frame pacing (`LARP_EVEN_PACING=1`), and non-thrashing overlay resource lifetime management.
- **Upscaling & Frame Generation:** Built-in support for AMD FidelityFX (FSR 4 / 3 / 2 + Frame Gen), NVIDIA DLSS / Streamline, and Intel XeSS.
- **Radeon Stability & Fidelity:** Shadow-ray candidate capping in dense foliage (`shaders/replace/trace_shadow_rays.hlsli`) and dynamic weather/season progression fixes (`LARP_WEATHER_FIX=1`).
- **Clean Desktop Integration:** Window title, Alt-Tab switcher, Task Manager, and Win32 metadata cleanly branded as **Leonida 6**.

---

## Hotkeys

| Key | Action |
| :--- | :--- |
| `F10` | Open / close in-game Settings overlay |
| `F11` | Toggle Auto Perf Alerts |
| `F9` | Toggle live performance HUD (FPS, frame time, VRAM) |
| `F7` | Switch camera perspective (first / third person) |
| `F8` | Cycle vehicle camera auto-center mode |
| `F5` | Toggle on-foot mouse and keyboard mode |
| `F6` | Toggle cursor lock |
| `[` / `]` | Lower / raise aim sensitivity |

---

## Keyboard & Mouse Controls

The default layout follows GTA V on PC. Every key can be changed live in **F10 → Controls** or by editing `bindings.ini` next to `leonida6.exe` (several keys can share one action, separated by commas).

### On foot

| Key | Action |
| :--- | :--- |
| `W` `A` `S` `D` / Mouse | Move / look |
| `Left click` / `Right click` | Fire / aim |
| `Shift` | Sprint |
| `Space` | Jump |
| `Ctrl` | Crouch / stealth |
| `C` or `Middle click` | Look behind |
| `Q` (or `Mouse5`) | Take cover |
| `Tab` / `Scroll wheel` | Weapon wheel / switch weapon |
| `R` | Reload / melee attack |
| `B` | Block / counter |
| `F` | Enter or exit a vehicle |
| `E` or `Right arrow` | Interact / open doors |
| `G` | Throw grenade |
| `X` | Swap aiming shoulder |
| `Z` | Walk slowly (hold) |
| `V` | View / camera |
| `Esc` / `P` | Pause menu / pause |

### In a vehicle

| Key | Action |
| :--- | :--- |
| `W` `A` `S` `D` | Accelerate, steer, brake / reverse |
| `Space` | Handbrake |
| `N` | Horn (rebindable, for example to `E` in **F10 → Controls**) |
| `H` | Headlights |
| `Q` (hold) | Radio wheel / vehicle menu |
| `Left arrow` / `Right arrow` | Radio wheel / next station |
| `T` | Swing the car door or kick from a bike |
| `Right click` | Aim from the vehicle |
| `F` | Exit |

### Aircraft

| Key | Action |
| :--- | :--- |
| `Shift` / `Ctrl` | Pitch forward / back |
| `Q` / `E` | Yaw left / right |
| `G` | Landing gear |

More flight keys (throttle, roll, fire) and every other binding are listed under **F10 → Controls**.

---

## Quick Start

1. Download **`leonida6-win64.zip`** (and `SHA256SUMS.txt`) from the **[Releases](../../releases)** page and extract it into a dedicated folder outside your game directory.
2. Verify checksums (optional):
   ```powershell
   Get-FileHash .\leonida6-win64.zip -Algorithm SHA256
   ```
3. Launch either:
   - **GUI Launcher (recommended):** Run `leonida6-launcher.exe`, pick your game folder on the **Play** tab, click **Runtimes → Install** (D3D12 Agility SDK, FSR, DLSS, SDL3), and press **Play**.
   - **Direct Play Wrapper:** Run `.\scripts\get-runtimes.ps1 -Components D3D12,FSR,SDL3`, put your game folder path inside `game-dir.txt` next to `leonida6.exe`, and run `Leonida6-Play.exe` (or `.\scripts\launch.ps1`).

---

## Useful Environment Variables

| Variable | Example | Description |
| :--- | :--- | :--- |
| `LARP_RESOLUTION` | `1920x1080` | Output resolution |
| `LARP_FRAME_RATE` | `60` | Override F10 frame-rate cap |
| `LARP_EVEN_PACING` | `1` | Enforce even frame-to-frame pacing |
| `LARP_ANISO` | `16` | Force anisotropic filtering (`2`–`16`) |
| `LARP_KEPT_MIPS_MB` | `2560` | Idle texture-mip cache budget (MB) |
| `LARP_WEATHER_FIX` | `1` | Enable dynamic weather & season progression fixes |
| `LARP_OVERLAY_THEME` | `accent=#7851A9;...` | Customize F10 menu palette |
| `LARP_DATA_DIR` / `LARP_CACHE_DIR` | `.\data` / `.\cache` | Custom portable saves and shader-cache paths |

---

## Building from Source

### Prerequisites
- **Rust** (`x86_64-pc-windows-msvc` toolchain)
- **Visual Studio 2022 Build Tools** (Desktop C++ x64 workload + Windows 10/11 SDK providing `dxc.exe` and `rc.exe`)
- **Node.js 20+** (only required for building the Tauri GUI launcher)

### Core Runtime (`leonida6.exe`)
```cmd
"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
cargo build --release --target x86_64-pc-windows-msvc -p larp --bin leonida6
```

### GUI Launcher (`leonida6-launcher.exe`)
```powershell
cd launcher
npm install
npm run build
cd src-tauri
cargo build --release --locked
```

### Portable Play Wrapper (`Leonida6-Play.exe`)
```powershell
& "C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe /optimize+ `
  "/out:Leonida6-Play.exe" "/win32icon:apps\larp\leonida6.ico" `
  /reference:System.Windows.Forms.dll "scripts\Leonida6Launcher.cs"
```

---

## Project Layout

```text
├── apps/larp/               # Main leonida6.exe entry point, hooks, weather, build scripts
├── crates/
│   ├── larp-gpu/            # D3D12 translation, FSR/DLSS/XeSS, aniso, Anti-Lag 2, overlays
│   ├── larp-hle/            # HLE modules, input, F10 settings
│   ├── larp-shader/         # DXIL shader translator & optimizer
│   ├── larp-game/           # Title hook specs, settings definitions
│   ├── larp-ultrawide/      # Built-in ultrawide & aspect-ratio patching
│   └── larp-loader/         # PE loader, TLS & detour engine
├── launcher/                # Tauri v2 desktop launcher (TypeScript + Rust)
├── shaders/replace/         # Hand-written HLSL replacement shaders
└── scripts/                 # Launch, runtime-fetch, and release packaging scripts
```

---

## License

Licensed under the terms in [LICENSE](LICENSE).
