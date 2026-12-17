# Leonida 6

![Platform](https://img.shields.io/badge/platform-Windows%20x64-0078D6?style=flat-square)
![Graphics](https://img.shields.io/badge/graphics-Direct3D%2012-107C10?style=flat-square)
![Language](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri-DEA584?style=flat-square)
![License](https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square)

**Leonida 6** is a standalone Windows x64 Direct3D 12 compatibility runtime and graphics/fidelity layer designed for high frame rates, clean frame pacing, and full PC control. This release (v1.0.2) is built on upstream VODKA **v0.7.0** with the Leonida 6 patches merged on top.

> **Note:** This repository and its releases contain **no original game files, game executables, game assets, saves, shader caches, or proprietary SDK binaries.** Supply your own copy of the title.

---

## Highlights

### F10 In-Game Settings Menu
Press **`F10`** anytime in-game to open the live overlay menu:

- **Graphics & Fidelity:** Window mode (Borderless, Windowed, or Fullscreen), frame-rate cap, upscaler mode (FSR / DLSS / XeSS), sharpening, ray-tracing & shadow quality, and ultrawide framing.
- **Picture and effects:** Live first-person / third-person FOV sliders (`F7` camera toggle, `F8` vehicle camera auto-center), motion blur, gamma, and screen effects.
- **Mods:** money and teleport actions in the Mods page.

---

### What is not in this release

This release is based on VODKA v0.7.0, so features that only exist in later upstream versions (v0.7.4–v0.7.6) are intentionally absent: Rain Fix, the F11 performance-alert advisor, neural rendering (DLSS 5), HDR picture sliders, Frame Warp reach, and adaptive streaming. Launcher entries and F10 settings the v0.7.0 engine does not implement were removed.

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
| `F9` | Toggle live performance HUD (frosted-glass panel: FPS, frame time, VRAM) |
| `F7` | Switch camera perspective (first / third person) |
| `F8` | Cycle vehicle camera auto-center mode |
| `F5` | Toggle on-foot mouse and keyboard mode |
| `F6` | Toggle cursor lock |
| `[` / `]` | Lower / raise aim sensitivity |

---

## Keyboard & Mouse Controls

Every Xbox controller button, trigger and stick has a key, so each action in the game's controller manual works on keyboard and mouse. The keys follow the game's own controller layout automatically. Change any of them live in **F10 → Controls** or in `bindings.ini` next to `leonida6.exe` (several keys can share one action, separated by commas).

Names below are Xbox buttons. A button marked "hold" is held down, and `+` means hold the first and press the second.

### Everywhere

| Xbox | Keyboard & mouse |
| :--- | :--- |
| Map (View) | `V` |
| Pause (Menu) | `Esc` or `P` |
| Show HUD & objective (D-Pad Down); Quick Navigation (hold) | `Down arrow` |
| Phone (D-Pad Up); WAiNK app (hold) | `Up arrow` |
| Radio change station (D-Pad Left); Radio menu (hold) | `Left arrow` |
| Partner menu (D-Pad Right hold) | `E` or `Right arrow` |
| Switch character (D-Pad Right hold + RB) | `E` + `Q` |
| Hand over the wheel (D-Pad Right hold + A) | `E` + `Space` |
| Look / turn camera (Right Stick) | Mouse |
| Look behind (R3 hold) | `C` or `Middle click` |
| Weapon wheel (LB hold) | `Tab` |
| Focus (L3 + R3) | `Caps Lock` or `Mouse4` |
| Inspect surroundings (LT + R3) | `Right click` + `C` |
| Shoot on foot and swimming (RT) | `Left click` |
| Shoot in vehicles, aircraft, bicycles and parachute (RB) | `Left click` in a vehicle, otherwise `Q` or `Mouse5` |

### On foot

| Xbox | Keyboard & mouse |
| :--- | :--- |
| Move (Left Stick) | `W` `A` `S` `D` |
| Run (L3 click) | `Shift` |
| Jump, climb, slide over hood, move around a corner (A) | `Space` |
| Crouch, rest / sit, reject a phone call (B) | `Ctrl` |
| Lean on a wall (R3 click) | `C` or `Middle click` |
| Take cover / leave cover (RB) | `Q` or `Mouse5` |
| Interact: doors, items, vehicles (Y) | `F` |
| Interact with people, whistle (LT hold) | `Right click` (hold) |
| Check engine (LB) | `Tab` |
| Scan vehicle, push a jet ski (RB hold) | `Q` (hold) |
| Shove vehicle, clear out trunk (X hold) | `R` (hold) |
| Flip an overturned vehicle (L3, then X hold) | `Shift`, then `R` (hold) |
| Flip the bird (LT hold + RB hold) | `Right click` + `Q` |
| Flick cigarette (LT hold + RT) | `Right click` + `Left click` |
| Grab an enemy (RT hold); throw an object (RT) | `Left click` |
| Stealth takedown (X tap) | `R` |

### Aiming

| Xbox | Keyboard & mouse |
| :--- | :--- |
| Aim (LT hold) | `Right click` |
| Zoom / throw path (R3 click) | `Middle click` or `C` |
| Zoom scope in / out (D-Pad Up / Down) | `Up arrow` / `Down arrow` |
| Switch shoulder (D-Pad Left) | `Left arrow`, or `X` without jumping |
| Detonate explosives (D-Pad Right) | `Right arrow` or `E` |
| Quick swap weapon (Y) | `F` |
| Quick throw (RB hold) | `Q` (hold) or `G` |
| Crouch (B) | `Ctrl` |
| Holster weapon (LB) | `Tab` |
| Aim grenade / explosive (LT hold); throw (RT); pull the pin (RT hold) | `Right click`; `Left click`; `Left click` (hold) |

### Melee

Hold **Right click** to lock on, as you do with LT on the controller.

| Xbox | Keyboard & mouse |
| :--- | :--- |
| Lock-on / strafe (LT hold) | `Right click` (hold) |
| Punch / kick (X); heavy attack (X hold) | `R`; `R` (hold) |
| Grapple (RT hold) | `Left click` (hold) |
| Follow-up, vulnerable position, chokehold (X) | `R` |
| Block (A hold); counter / dodge (A) | `Space` (hold); `Space` just before the hit lands |

### Cars, motorcycles, bicycles and boats

| Xbox | Keyboard & mouse |
| :--- | :--- |
| Turn (Left Stick) | `A` `D` |
| Accelerate / pedal (RT) | `W` |
| Brake / reverse (LT) | `S` |
| Handbrake (A); bicycle sprint (A) | `Space` |
| Horn / nitrous (L3 click); bicycle bell | `N` (or `E` if you rebind `Horn`) |
| Headlights, bicycle bunnyhop (B); duck (B hold) | `R`; `R` (hold) |
| Wheelie / stoppie (Left Stick Up / Down) | `Shift` / `Ctrl` |
| Interact (D-Pad Up hold) | `Up arrow` (hold) |
| Vehicle menu (D-Pad Left hold) | `Q` (hold) or `Left arrow` (hold) |
| Vehicle info on HUD (D-Pad Down) | `Down arrow` |
| Turn signals (D-Pad Left / Right) | `Left arrow` / `Right arrow` |
| Radio on / off (D-Pad Left double tap) | `Left arrow` (double tap) |
| Auto-drive (D-Pad Down hold + Menu, then B hold) | `Down arrow` (hold) + `Esc`, then `R` (hold) |
| Draw sidearm (LB); select vehicle weapon (LB hold) | `Tab`; `Tab` (hold) |
| Hit with the door, bike or scooter kick (X) | `X` |
| Middle finger (RB) | `Left click` or `Mouse5` |
| Yell at pedestrians and drivers (R3 click) | `C` or `Middle click` |
| Exit (Y); stop then exit (Y hold); jump out (Y double tap) | `F`; `F` (hold); `F` (double tap) |

### Planes and helicopters

| Xbox | Keyboard & mouse |
| :--- | :--- |
| Pitch (Left Stick Up / Down) | `Shift` (nose down) / `Ctrl` (nose up) |
| Roll (Left Stick Left / Right) | `A` / `D` |
| Throttle up, gain altitude (RT) | `Left click` |
| Throttle down, descend (LT) | `Right click` |
| Yaw / turn left and right (X / B) | `Q` / `E` |
| Landing gear (L3 click) | `G` |
| Fire armed aircraft (RB) | `Mouse5` |
| Select weapon (LB hold) | `Tab` (hold) |
| Exit (Y); vehicle menu (D-Pad Left hold); phone (D-Pad Up) | `F`; `Left arrow` (hold); `Up arrow` |

Dedicated throttle, roll and fire keys (`FlightThrottleUp`, `FlightRollLeft` and so on) are unset by default. Set `Profile = classic` in `bindings.ini` for the classic PC flight layout, or bind them in **F10 → Controls**.

### Swimming, diving and parachute

| Xbox | Keyboard & mouse |
| :--- | :--- |
| Move / turn (Left Stick) | `W` `A` `S` `D` |
| Swim faster (L3) | `Shift` |
| Dive (RB) | `Q` |
| Surface, dive in, open parachute (A); dive in with a trick (A hold) | `Space`; `Space` (hold) |
| Aim / strafe underwater (LT hold) | `Right click` |
| Parachute brake left / right (LT / RT) | `Right click` / `Left click` |
| Detach parachute (Y) | `F` |

### Also in the game

| Action | Key |
| :--- | :--- |
| Walk slowly (hold) | `Z` |
| Aim sensitivity down / up | `[` / `]` |
| On-foot mouse and keyboard mode; cursor lock | `F5`; `F6` |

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
