# Changelog

## v1.0.1

- **8 GB / low-VRAM cards:** idle DLSS Super Resolution memory is released under Ray Reconstruction on GPUs with 10 GiB or less, GPU memory guards, and pressure-gated VRAM alerts with context-aware hints (180 s cooldown).
- **Launcher:** GPU architecture detection, a live VRAM fit bar with warning badges, and one-click **Trim-to-fit / Undo**. Version shown as **v1.0.1**, royal purple default theme, **By Spoofzy** credit, Fluxer / Ko-fi cards removed, and a new purple **L** app icon.
- **Performance:** CPU prep and frame-pacing overhaul, fixed driving texture-streaming stalls, safer SMT/hybrid CPU audio placement, a startup warm-up of the NVIDIA shader cache, and bounded in-world shader waits.
- **F10:** Picture is split into **Picture** and **HDR & FX**, with HDR picture settings, live HUD brightness, Rain Fix, and **Auto Perf Alerts** (F11) with a live limiter advisor. The frame-rate advisor knows F10's 240 FPS cap. Window mode now offers **Borderless**, **Windowed**, and **Fullscreen** (full-screen mode that switches the monitor to the game's resolution with Windows full-screen optimisations; D3D12 on Windows 10+ has no exclusive full-screen mode).
- **Keyboard Personal wheel:** The PERSONAL tab now works on mouse and keyboard too — `Tab` opens the wheel, `Q` (or Mouse 5) switches to PERSONAL, the mouse aims the stick, and `R` / `F` strip or restore while it is open.
- **Mouse & keyboard:** new native **Melee** action (`Melee = R`) that triggers the game's light melee attack on foot whatever the controller layout. The X key no longer jumps on foot (Space does); while aiming it swaps shoulders, and in vehicles it still answers X prompts. Added LarpCity-style keyboard extras: **RadioWheel = Q** (driving radio wheel / vehicle menu on D-pad Left), **Walk = Z** with **WalkScale** slow-walk, **LeftStickDrag = Mouse4** / **RightStickDrag = R, Mouse5** puzzle stick drag with **StickDragRange**, separate **Pause** and **Map** keys, **LmbMelee**, **AdsSensitivity**, **WheelInvert**, and **Profile = classic / modern / custom**. Flight adds **FlightThrottleUp/Down**, **FlightRollLeft/Right**, **FlightFire**, **FlightMouse**, plus `flight_yaw_*` / `flight_pitch_down/up` / `flight_gear` aliases and numpad keys (`NumAdd`, `NumSubtract`, `NumMultiply`, `NumDivide`, `NumDecimal`). Classic profile binds the LarpCity classic PC flight layout.
- **GTA V-style keys:** defaults now follow GTA V on PC — `Ctrl` crouches, `C` (or middle click) looks behind, `Q` is cover and the vehicle radio wheel, `G` throws, `Z` walks slowly. The README now lists every Xbox controller action with its keyboard and mouse key (door swing and kick are `X` in a vehicle, block is `Space` while locked on with right click, punch is `R`).
- `LARP_HEAP_DIRECT` is now off by default (the sharded upload path measured faster); set `LARP_HEAP_DIRECT=1` for the old behaviour.

## v1.0.0

- Standalone **Leonida 6** rebrand across core runtime (`leonida6.exe`), GUI launcher (`leonida6-launcher.exe`), desktop wrapper (`Leonida 6.exe`), window title bar, and Win32 version metadata.
- Added **Personal** quick-select wheel tab with per-slot declothing/restore, Vice City circular UI, and exact native tab alignment.
- Added F10 **Mods** menu enhancements including **All strippers nude** (with clean outfit restore and zero idle CPU/GPU cost) and **Teleport to strip club**.
- Added fidelity & performance improvements: 16× anisotropic filtering, AMD Anti-Lag 2, non-thrashing overlay resource holding, zero-overhead idle script hook, and shadow-ray candidate capping.
