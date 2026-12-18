# Kon-Tiki 2 — Wi-Fi & Bluetooth Mainline Bring-Up (Linux 6.12 + Debian 13)

> [!NOTE]
> **Scope & Status:**
> This document records the software architecture, backports, isolated Device Tree, kernel configuration, host compilation results, and minimal Debian 13 userspace integration for `WCN3990` Wi-Fi (`ath10k_snoc`) and Bluetooth (`hci_qca`) on ONYX BOOX Kon-Tiki 2 (`SDM636`).
> **Physical hardware validation on the Kon-Tiki 2 unit has NOT been run yet** (see [WIRELESS_VALIDATION_RUNBOOK.md](WIRELESS_VALIDATION_RUNBOOK.md)). Compilation results below are host ARM64 build verification only (`VERIFIED_SOURCE`).

Related deliverables:
- Hardware pinout, clocks, regulators, interrupts, and SoC IPC map: [WIRELESS_HARDWARE_MAP.md](WIRELESS_HARDWARE_MAP.md)
- Firmware paths, OTA (`update.upx`) vs `linux-firmware` comparison, and licensing: [FIRMWARE_REQUIREMENTS.md](FIRMWARE_REQUIREMENTS.md)
- Sequential 11-stage hardware verification protocol: [WIRELESS_VALIDATION_RUNBOOK.md](WIRELESS_VALIDATION_RUNBOOK.md)
- Debian 13 wireless configs: [configs/wireless/README.md](../../configs/wireless/README.md)

---

## 1. Mainline Linux 6.12 Readiness & SDM636/SDM660 Comparison

### 1.1 Subsystem Audit (Linux 6.12.0 vs. GlassineOS 7.3.0 / Community SDM636 Ports)

| Subsystem | Upstream Linux `6.12.0` Status | Comparison with `GlassineOS/linux` (`7.3.0`, Note Air 1) & SDM636/660 Ports | Action for Kon-Tiki 2 |
|---|---|---|---|
| **`ath10k_snoc` (`snoc.c`, `qmi.c`, `core.c`)** | Full `qcom,wcn3990-wifi` SNOC, `qcom,no-msa-ready-indicator`, `firmware-name`, and `"mpss"` SSR notifier support | Identical driver binding path (`wifi@18800000`, `anoc2_smmu` SIDs `0x1a00`/`0x1a01`, 12 CE IRQs) | Use upstream `6.12.0` driver unchanged (`CONFIG_ATH10K=y/m`, `CONFIG_ATH10K_SNOC=y/m`) |
| **`qcom_q6v5_mss` (`remoteproc@4080000`)** | Full SDM630/SDM636/SDM660 `qcom,sdm660-mss-pil` support; `rproc->auto_boot = false` (`qcom_q6v5_mss.c:2001`) | Matches Note Air 1 (`sdm636`), Xperia Nile (`sdm630`), and Xperia Ganges (`sdm636`) | Set per-board `firmware-name` (`mba.mbn`, `modem.mdt`); managed via `kontikios-wireless-radio.service` -> `kontikios-wireless-ctl up\|down` |
| **QCOM PD Mapper (`qcom_pd_mapper.c`)** | **Gap in `6.12.0`:** matches `qcom,sda660` and `qcom,sdm660`, omitting `qcom,sdm630` and `qcom,sdm636` -> `-ENODEV` | GlassineOS `7.3.0` matches `qcom,sdm630` and `qcom,sdm636` via `sdm630_domains` (no CDSP PD) | **Backport [`0001-soc-qcom-pd-mapper-add-sdm630-sdm636-support.patch`](../../../kernel/tools/boot/patches/0001-soc-qcom-pd-mapper-add-sdm630-sdm636-support.patch)** |
| **SoC DTS (`sdm630.dtsi`)** | **Gap in `6.12.0`:** defines `wlan_msa_mem@85700000` and `anoc2_smmu` but omits `wifi@18800000` | GlassineOS `sdm630.dtsi` includes `wifi: wifi@18800000` | **Backport [`0002-arm64-dts-qcom-sdm630-add-wcn3990-wifi-node.patch`](../../../kernel/tools/boot/patches/0002-arm64-dts-qcom-sdm630-add-wcn3990-wifi-node.patch)** |
| **Bluetooth (`hci_qca.c`, `btqca.c`)** | Full `qcom,wcn3990-bt` serdev support (`3.2 Mbps`, Qualcomm IBS sleep, power-on Tx pulse) | Note Air 1 uses identical `blsp2_uart1` (`gpio16..19`) and `vddio`/`vddxo`/`vddrf`/`vddch0` rails | Enable `&blsp2_uart1` + `wcn3990-bt` child in Kon-Tiki 2 wireless DTS (`CONFIG_BT_HCIUART_QCA=y`) |
| **RPM-SMD Regulators (`qcom_smd-regulator.c`)** | Full `pm660` and `pm660l` LDO/SMPS/BOB support (`allow-set-load` + ramp delays) | Same PM660/PM660L regulator topology as Note Air 1 (`s5`/`l5`/`l6`/`l9`/`l13`/`l19`/`bob`) | Wire exact stock voltage ranges in board DTS; preserve Note Air `pm660_s5`/`l6` DSI warning for future M5 merge |
| **QRTR / GLINK / SMP2P / RMTFS** | In-kernel `qrtr_ns_init()` (`net/qrtr/ns.c`), `rpmsg_qcom_glink_smem`, `qcom_smp2p`, `qcom_rmtfs_mem` | Equivalent to SDM636 mainline ports; no userspace `qrtr-ns` needed | Enable in `wireless.config`; run `rmtfs-ro.service` (`-o /run/rmtfs -s`), `tqftpserv`, and `kontikios-qrtr-diag-sink.service` |
| **SMMU / IOMMU** | `CONFIG_ARM_SMMU=y`, `CONFIG_ARM_SMMU_QCOM=y`, `CONFIG_QCOM_IOMMU=y` require explicit `CONFIG_IOMMU_SUPPORT=y` | Note Air defconfig enables full IOMMU stack | Explicit `CONFIG_IOMMU_SUPPORT=y` in `wireless.config` (`allnoconfig` would otherwise drop `ARM_SMMU` silently) |

### 1.2 Why Kon-Tiki 2 Is Well-Aligned with Mainline SDM636 Ports

Compared against Note Air 1 (`sdm636-onyx-noteair.dts` in `GlassineOS/linux`), Kon-Tiki 2 shares the same SDM636 SoC, PM660 + PM660L PMIC pair, WCN3990 SNOC Wi-Fi (`0x18800000`), `blsp2_uart1` Bluetooth (`0xc1af000`, `gpio16..19`), `remoteproc_mss` (`0x4080000`), and `pm660_l6` coupling between RF and MDSS DSI0 `vdda-1p2`. The primary Kon-Tiki 2 differences honored by this bring-up tree are:
1. Preserving `gpio-reserved-ranges = <0 114>;` on `&tlmm` until display/GPIO agents isolate the M2 TLMM stall (safe because `pinctrl-msm` muxes `gpio16..19` via `msm_pinconf_ops` without calling `gpiod_get()`, and `wifi@18800000` uses zero TLMM GPIOs).
2. Keeping `# CONFIG_SERIAL_MSM_CONSOLE is not set` while enabling `CONFIG_SERIAL_MSM=y` for `blsp2_uart1`, avoiding earlycon/UART2 hangs from ABL's hardcoded `console=ttyMSM0` `bootargs`.
3. Disabling `&sdhc_1`, `&sdhc_2`, `&mdss`, `&adreno_gpu`, `&venus`, and `&adsp_pil` so RAM-only `fastboot boot` validation never touches eMMC or uninitialized display hardware.

---

## 2. Implementation Artifacts

| Repository (`branch`) | Artifact Path | Purpose |
|---|---|---|
| `kernel` (`wireless-bringup`) | `tools/boot/patches/0001-soc-qcom-pd-mapper-add-sdm630-sdm636-support.patch` | Adds `sdm630_domains` and `qcom,sdm630`/`qcom,sdm636` match entries to `qcom_pd_mapper.c` |
| `kernel` (`wireless-bringup`) | `tools/boot/patches/0002-arm64-dts-qcom-sdm630-add-wcn3990-wifi-node.patch` | Adds disabled `wifi@18800000` (`qcom,wcn3990-wifi`) base node to `sdm630.dtsi` |
| `kernel` (`wireless-bringup`) | `tools/boot/patches/0003-arm64-dts-qcom-add-kontiki2-wireless-dts.patch` | Adds `sdm636-onyx-kontiki2-wireless.dts` to upstream `arch/arm64/boot/dts/qcom/Makefile` |
| `kernel` (`wireless-bringup`) | `tools/boot/sdm636-onyx-kontiki2-wireless.dts` | Isolated Kon-Tiki 2 WCN3990 Wi-Fi/BT RAM-boot DTS (`SPDX-License-Identifier: GPL-2.0-only`) |
| `kernel` (`wireless-bringup`) | `tools/boot/wireless.config` | Built-in (`=y`) Linux `6.12` config fragment layered after `mainline-probe.config` (+ `trixie-ram.config`) |
| `kernel` (`wireless-bringup`) | `tools/boot/wireless-modules.config` | Modular (`=m`) overlay fragment for Debian 13 rootfs kernel module packages |
| `kernel` (`wireless-bringup`) | `tools/boot/wireless-diag.sh` | Read-only target diagnostic snapshot (DT nodes, remoteproc, QRTR, regulators, `rfkill`, `iw`, `btmgmt`, `dmesg`) |
| `kernel` (`wireless-bringup`) | `tools/boot/test_wireless_build.py` | Offline unit tests checking DTS safety invariants, Kconfig guards, patch set, and `sh -n` syntax |
| `hw-discovery` (`wireless-research`) | `tools/wireless/pack_ath10k_bdf.py`, `extract_ota_wireless.py`, `check_firmware_manifest.py`, `test_wireless_tools.py` | Offline BDF inspector/packer, `.upx`/partition extractor (no private NVRAM/MACs), `/lib/firmware` manifest checker |
| `kontikios` (`wireless-bringup`) | `configs/wireless/...` | Minimal Debian 13 `iwd`, `systemd-networkd`, `systemd-resolved`, `sshd`, BlueZ, `udev`, and `systemd` templates |

---

## 3. Host Compilation Results (Linux 6.12.0 ARM64)

> [!IMPORTANT]
> Compilation was performed with LLVM/Clang `23.1.5` (`ARCH=arm64 LLVM=1`) on Linux `6.12.0` patched cleanly with `0001..0003`. Results prove compile-time and DT integration only — physical runtime behavior remains `UNVERIFIED`.

| Build Variant | Kconfig Layers (`allnoconfig`) | Output Artifacts | Verified Invariants |
|---|---|---|---|
| **Built-in (`=y`) RAM probe** | `mainline-probe.config` + `trixie-ram.config` + `wireless.config` | `Image` (`9.2 MiB`), `sdm636-onyx-kontiki2-wireless.dtb` (`46 KiB`) | `IOMMU_SUPPORT=y`, `ARM_SMMU=y`, `ARM_SMMU_QCOM=y`, `QCOM_IOMMU=y`, `QCOM_Q6V5_MSS=y`, `QCOM_PD_MAPPER=y`, `QCOM_RMTFS_MEM=y`, `QRTR=y`, `QRTR_SMD=y`, `ATH10K_SNOC=y`, `BT_HCIUART_QCA=y`, `BT_HIDP=y`, `UHID=y`, `RFKILL=y`, `# CONFIG_SERIAL_MSM_CONSOLE is not set`, `# CONFIG_BLOCK is not set`, `# CONFIG_MMC is not set`, `# CONFIG_DRM is not set`, `# CONFIG_FB is not set` |
| **Modular (`=m`) Debian 13** | `+ wireless-modules.config` (`CONFIG_MODULE_COMPRESS_ZSTD=y`) | `Image` (`7.8 MiB`), `sdm636-onyx-kontiki2-wireless.dtb` (`46 KiB`), `27` `.ko` modules | Built modules: `ath10k_core.ko`, `ath10k_snoc.ko`, `ath.ko`, `cfg80211.ko`, `mac80211.ko`, `rfkill.ko`, `btqca.ko`, `hci_uart.ko`, `bluetooth.ko`, `bnep.ko`, `hidp.ko`, `rfcomm.ko`, `uhid.ko`, `qcom_q6v5_mss.ko`, `qcom_pd_mapper.ko`, `rmtfs_mem.ko`, `qrtr.ko`, `qrtr-smd.ko`, `qmi_helpers.ko`, `qcom_pdr_msg.ko`, `mdt_loader.ko`, `qcom_common.ko`, `qcom_pil_info.ko`, `qcom_q6v5.ko`, `qcom_sysmon.ko`, `crc16.ko`, `libarc4.ko` |

Decompiled DTB inspection (`dtc -I dtb -O dts sdm636-onyx-kontiki2-wireless.dtb`) verified:
- `compatible = "onyx,kontiki2", "qcom,sdm636";`
- `gpio-reserved-ranges = <0x00 0x72>;` (`<0 114>` preserved)
- `remoteproc@4080000` (`status = "okay"`, `firmware-name = "qcom/sdm636/onyx/kontiki2/mba.mbn", "qcom/sdm636/onyx/kontiki2/modem.mdt";`)
- `wifi@18800000` (`compatible = "qcom,wcn3990-wifi"`, `iommus = <&anoc2_smmu 0x1a00>, <&anoc2_smmu 0x1a01>`, `12` CE IRQs, `qcom,no-msa-ready-indicator`, `firmware-name = "onyx_kontiki2"`, `status = "okay"`)
- `serial@c1af000/bluetooth` (`compatible = "qcom,wcn3990-bt"`, `max-speed = <0x30d400>`, `status = "okay"`)
- `mmc@c0c4000` (`sdhc_1`), `mmc@c084000` (`sdhc_2`), and `display-subsystem@c900000` (`mdss`) remain `status = "disabled"`.

---

## 4. Minimal Debian 13 Userspace Architecture

### 4.1 Supplicant Choice: `iwd` vs. `wpa_supplicant`

For Kon-Tiki 2 (constrained E-Ink tablet running headless/minimal Debian 13 Trixie), **`iwd` is the intended minimal daemon once `CONFIG_CRYPTO_DES=y` is built in, while `wpa_supplicant` (`wpa_supplicant-wlan0.conf.example`) is the `VERIFIED_DEVICE` bring-up fallback**:

- During Run 2 hardware verification (`eb9d6c29...`, built without `CONFIG_CRYPTO_DES`), `iwd` exited `1` at startup because `iwd` 3.x runs an `AF_ALG` cipher self-test requiring `ecb(des)` / `cbc(des3_ede)` even for WPA2-PSK/SAE networks. Switching to `wpa_supplicant` (which runs crypto in userspace OpenSSL) passed WPA2-PSK association, DHCP, DNS, HTTP, and reconnect (`VERIFIED_DEVICE`).
- Both paths remain supported cleanly: `wireless.config` adds `CONFIG_CRYPTO_DES=y` (`VERIFIED_OFFLINE`) to unblock `iwd`, while `wpa_supplicant` provides a zero-risk proven fallback with minimal extra dependencies if no `AF_ALG` DES support is desired.

| Criterion | `iwd` (`iNet Wireless Daemon`, **Selected**) | `wpa_supplicant` (Legacy Alternative) |
|---|---|---|
| **Runtime Architecture** | Single C daemon built on `ELL` (Embedded Linux Library); talks directly to kernel `nl80211` and kernel `AF_ALG` crypto sockets | Uses external OpenSSL (`libssl3`/`libcrypto3`), `libnl-3`/`libnl-genl-3`, and traditionally D-Bus / `wpa_cli` control sockets |
| **Memory & Dependency Footprint** | Lower resident footprint and minimal shared-library surface (no OpenSSL runtime loaded into supplicant RSS; no `NetworkManager` required) | Higher dependency count (`libssl3`, `libnl-*`); larger when paired with desktop managers (`NetworkManager`) |
| **Kernel Requirements** | Requires `CONFIG_CRYPTO_USER_API_{HASH,SKCIPHER,AEAD}`, `CONFIG_CRYPTO_{AES,CCM,GCM,CMAC,SHA256,SHA512,ECDH}`, and `CONFIG_KEY_DH_OPERATIONS` | Works with `cfg80211`/`mac80211` and standard `AF_PACKET` + `nl80211` (all satisfied by `wireless.config` as well) |
| **Power-Save & Roaming** | Native `PowerSave=true`, `DisablePeriodicScan=true` (avoids unnecessary radio wakeups when idle), WPA2-PSK + WPA3-SAE out of the box | Full WPA2/WPA3/Enterprise support, requires manual timer/bgscan tuning to limit idle scan wakeups |
| **DHCP Separation** | `EnableNetworkConfiguration=false` keeps `iwd` strictly responsible for 802.11 auth/assoc while `systemd-networkd` owns IP/routing | Same separation requires disabling `NetworkManager` and pairing with `systemd-networkd` or `dhcpcd` |

### 4.2 DHCP, DNS, SSH, Bluetooth, `rfkill`, and Power Management

- **DHCP & Routing (`systemd-networkd/25-wlan0.network`)**: Uses `DHCP=yes` and `IPv6AcceptRA=yes` with `RouteMetric=600` so when USB NCM (`192.168.249.2`) is plugged in during development, USB tether routes stay deterministic and non-conflicting while `wlan0` provides gateway/internet routing. Zero additional DHCP daemon package (`dhcpcd`/`isc-dhcp-client`) is required.
- **DNS (`systemd-resolved/resolved.conf.d/10-kontikios-dns.conf`)**: Uses existing `systemd-resolved` with `LLMNR=no`, `MulticastDNS=no`, and `Cache=yes` to eliminate periodic multicast radio wakeups on battery.
- **SSH over Wi-Fi (`ssh/sshd_config.d/20-kontikios-wireless.conf`)**: Binds globally with `PasswordAuthentication no`, `PermitRootLogin prohibit-password`, `PubkeyAuthentication yes`, and keepalive (`ClientAliveInterval 30`, `ClientAliveCountMax 3`), allowing seamless transition between USB NCM and Wi-Fi SSH sessions (tested cleanly in Stage 8 USB unplug test).
- **Bluetooth (`bluetooth/main.conf`)**: Installs `bluez` (`bluetoothd`) configured with `ControllerMode = dual`, `JustWorksRepairing = never`, `GATT Cache = yes`, and **`AutoEnable = false`** so WCN3990 Bluetooth UART/RF stays quiescent at boot until `bluetoothctl power on` or `btmgmt power on`.
- **RFKILL & Wi-Fi Power Save (`udev/90-wcn3990-pm.rules`)**: Kernel `CONFIG_RFKILL=y/m` provides standard soft-block switches (`rfkill block wifi` / `rfkill block bluetooth`). Upon `wlan*` `add`, udev executes `/usr/sbin/iw dev $name set power_save on`, complementing `CONFIG_CFG80211_DEFAULT_PS=y` and `CONFIG_WQ_POWER_EFFICIENT_DEFAULT=y`.
- **QRTR, Modem Remoteproc & Safe RMTFS (`systemd/system/` & `bin/`)**:
  - `rmtfs-ro.service` prepares empty RAM-backed `/run/rmtfs/modem_{fs1,fs2,fsg,fsc}` and invokes `/usr/bin/rmtfs -o /run/rmtfs -s`; stock `rmtfs.service` (which scans eMMC `-P`) must stay masked.
  - `tqftpserv.service.d/10-kontikios.conf` guarantees `/tmp/tqftpserv` exists as a directory so `tqftpserv` serves `/lib/firmware/wlanmdsp.mbn`.
  - `kontikios-qrtr-diag-sink.service` keeps MPSS `diag` task fed (`0x1001:0,2,4`) to prevent `Task starvation: diag` watchdog crashes.
  - `kontikios-wireless-radio.service` invokes `kontikios-wireless-ctl up|down` to handle BT `hci_uart_qca` init/rebind, MPSS start, QRTR service `69` wait, `ath10k_snoc` probe/rebind, deterministic LAA MAC assignment (`kontikios-wireless-mac` via `soc0/serial_number`), and clean `rfkill` -> `unbind` -> `remoteproc` shutdown.
