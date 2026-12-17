# Changelog

## v1.0.2

- **Base:** pristine upstream VODKA **v0.7.0** with the Leonida 6 v1.0.0 patches 3-way merged on top.
- **Carried from v1.0.0:** Leonida 6 rebrand across the runtime, launcher, window title and Win32 metadata; F10 menu with the Mods page (money support); Personal quick-select wheel; F9 frosted-glass performance panel; FOV controls and wake handling for joins; weather fix; 16x anisotropic filtering, AMD Anti-Lag 2, even frame pacing, wait-spin, and shadow-ray candidate capping.
- **Keyboard & mouse (v1.0.1 layer):** every Xbox controller action reachable from the default keys in every seat, GTA V-style layout (Ctrl crouch, C / middle click look behind, Z slow walk, N horn, R punch, Space block, X vehicle door/kick, Shift/Ctrl aircraft pitch). Change keys in **F10 -> Controls**, the launcher, or `bindings.ini`; README has the full controls table.
- **Fullscreen window mode:** F10 and the launcher now offer Borderless, Windowed, and Fullscreen. Fullscreen switches the monitor to the game's resolution (Windows `ChangeDisplaySettingsExW`, no DXGI exclusive fullscreen) and restores the desktop mode on leaving Fullscreen or exit.
- **Launcher:** royal purple default theme, **By Spoofzy** credit, purple **L** app icon, version **v1.0.2**, Fullscreen window-mode control, and the controls/keybind UI.
- **Dropped (only available in upstream v0.7.4–v0.7.6):** Rain Fix, the F11 performance-alert advisor, HDR picture sliders, DLSS 5 neural rendering, Frame Warp reach, adaptive streaming, and promoted-binding sidecar shaders. Settings for those are not exposed in F10 or the launcher.

## v1.0.0

- Standalone **Leonida 6** rebrand across core runtime (`leonida6.exe`), GUI launcher (`leonida6-launcher.exe`), desktop wrapper (`Leonida 6.exe`), window title bar, and Win32 version metadata.
- Added the **Personal** quick-select wheel with a circular overlay tab.
- Added F10 **Mods** menu enhancements including money support.
- Added fidelity & performance improvements: 16x anisotropic filtering, AMD Anti-Lag 2, non-thrashing overlay resource holding, zero-overhead idle script hook, and shadow-ray candidate capping.
