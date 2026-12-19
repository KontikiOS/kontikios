# Kon-Tiki 2 — Wireless Hardware Validation Runbook

> [!CAUTION]
> **Safety Rules Before Any Physical Run:**
> - **RAM-only probes (`fastboot boot`):** Never run `fastboot flash`, `erase`, or relock. Confirm stock Android (`Kon_Tiki2`, `sys.boot_completed=1`, build `13752`) via ADB before and after testing.
> - **No eMMC writes:** Keep `sdhc_1` disabled in `sdm636-onyx-kontiki2-wireless.dts` (or keep `CONFIG_MMC_RO_GUARD` active when mounting read-only partitions). Never run `rmtfs` pointing at writable `modemst1`, `modemst2`, `fsg`, or `fsc` partitions.
> - **Never report host compilation or QEMU runs as physical hardware validation.**

---

## Preconditions

1. Host Linux `6.12.0` ARM64 image + `sdm636-onyx-kontiki2-wireless.dtb` compiled cleanly and packed into an unsigned legacy v0 boot image (with `/lib/firmware` staged either in the rootfs or embedded initramfs).
2. Staged `/lib/firmware` passed `hw-discovery/tools/wireless/check_firmware_manifest.py`.
3. USB NCM (`192.168.249.2`) SSH access works independently as the out-of-band control channel.
4. `kernel/tools/boot/wireless-diag.sh` is available inside the target userspace.

---

## Sequential 11-Stage Validation Plan

### Stage 1 — Firmware Loading Readiness
- **Dependencies:** Rootfs/initramfs mounted; `/lib/firmware` populated; `CONFIG_FW_LOADER=y`.
- **Action:** Verify files exist before starting `remoteproc_mss`, `ath10k_snoc`, or `hci_qca`:
  ```sh
  ls -l /lib/firmware/qcom/sdm636/onyx/kontiki2/mba.mbn \
        /lib/firmware/qcom/sdm636/onyx/kontiki2/modem.mdt \
        /lib/firmware/ath10k/WCN3990/hw1.0/firmware-5.bin \
        /lib/firmware/ath10k/WCN3990/hw1.0/onyx_kontiki2/board-2.bin \
        /lib/firmware/qca/crbtfw*.tlv /lib/firmware/qca/crnv*.bin
  ```
- **Expected Result:** Every required file is readable; zero `Direct firmware load ... failed with error -2` messages in `dmesg`.
- **Failure Criteria:** Missing file (`-ENOENT` / `-2`), malformed ELF/BDF (`-EINVAL`), or unpatched `firmware-5.bin` missing `NON_BMI`.

### Stage 2 — Remoteproc (`4080000.remoteproc`), PD Mapper, and QRTR Initialization
- **Dependencies:** Stage 1; `CONFIG_QCOM_Q6V5_MSS`, `CONFIG_QCOM_PD_MAPPER` (with `qcom,sdm636` patch `0001`), `CONFIG_QRTR_SMD`, `CONFIG_RPMSG_QCOM_GLINK_SMEM`, `CONFIG_QCOM_SMP2P`. Optional RAM-backed `rmtfs -r /run/rmtfs -s` if MPSS requests RMTFS sectors.
- **Action:**
  ```sh
  echo start > /sys/class/remoteproc/remoteproc0/state
  cat /sys/class/remoteproc/remoteproc0/state
  cat /proc/net/qrtr
  dmesg | grep -iE "q6v5|remoteproc|pdm|qrtr|rmtfs"
  ```
- **Expected Result:** `remoteproc0/state` transitions `offline -> running`; GLINK `"mpss"` edge comes up; `qcom_pd_mapper` registers without `no support for the platform`; `WLFW_SERVICE_ID_V01` appears on QRTR.
- **Failure Criteria:** `remoteproc` stays `offline` (`-2`/`-22`), SCM authentication error (`-EACCES`), `PDM: no support for the platform`, or immediate MPSS crash/watchdog reset.

### Stage 3 — Wi-Fi Interface Registration (`ath10k_snoc`)
- **Dependencies:** Stage 2; `anoc2_smmu` (`CONFIG_ARM_SMMU`, `CONFIG_QCOM_IOMMU`); WCN3990 rails (`l5`, `l6`, `l9`, `l19`); `RPM_SMD_RF_CLK1_PIN`.
- **Action:**
  ```sh
  iw dev
  ip link show wlan0
  dmesg | grep -iE "ath10k|wlan|qmi|bdf"
  ```
- **Expected Result:** `ath10k_snoc` completes QMI MSA mem setup (`qcom,no-msa-ready-indicator`), downloads BDF from `onyx_kontiki2/board-2.bin`, receives `WLFW_FW_READY_IND`, and registers `phy0` / `wlan0`.
- **Failure Criteria:** `failed to register wlfw qmi client`, `failed to fetch board file`, `msa_ready` timeout, SMMU fault, or `wlan0` absent.

### Stage 4 — Regulatory Domain & Network Scanning
- **Dependencies:** Stage 3; `rfkill unblock wifi`; `wireless-regdb` (`/lib/firmware/regulatory.db`).
- **Action:**
  ```sh
  rfkill list
  rfkill unblock wifi
  ip link set wlan0 up
  iw reg get
  iw dev wlan0 scan | grep -E "SSID:|freq:|signal:|RSN:"
  ```
- **Expected Result:** `wlan0` is `UP`, `rfkill` reports `Soft blocked: no` / `Hard blocked: no`, and 2.4 GHz / 5 GHz beacons appear in scan output with plausible RSSI.
- **Failure Criteria:** `SIOCSIFFLAGS` error, empty scan in range of known APs (indicates wrong BDF/RF rail/antenna config), or firmware crash dump on scan.

### Stage 5 — WPA2 / WPA3-SAE Association
- **Dependencies:** Stage 4; `iwd` (`configs/wireless/iwd/main.conf`, requires `CONFIG_CRYPTO_DES=y`) or hardware-verified fallback `wpa_supplicant` (`configs/wireless/wpa_supplicant/wpa_supplicant-wlan0.conf.example`); kernel crypto (`AES`, `CCM`, `GCM`, `CMAC`, `DES`, `SHA256`, `CRYPTO_USER_API_*`, `KEY_DH_OPERATIONS`).
- **Action:**
  ```sh
  systemctl start iwd
  iwctl station wlan0 connect "<TEST_SSID>"
  iw dev wlan0 link
  ```
- **Expected Result:** `iwd` authenticates cleanly via WPA2-PSK (CCMP) and WPA3-SAE (if AP supports it); `iw dev wlan0 link` shows `Connected to ...`, bitrate, and signal level.
- **Failure Criteria:** 4-way handshake timeout, `AF_ALG` socket error (missing `CONFIG_CRYPTO_USER_API_*`), or immediate deauth/firmware assert.

### Stage 6 — DHCP & DNS Resolution
- **Dependencies:** Stage 5; `systemd-networkd` (`25-wlan0.network`) and `systemd-resolved` (`10-kontikios-dns.conf`).
- **Action:**
  ```sh
  networkctl status wlan0
  ip -br addr show wlan0
  ip route show
  resolvectl status wlan0
  ping -I wlan0 -c 3 <GATEWAY_IP>
  ```
- **Expected Result:** `wlan0` obtains IPv4 (and/or IPv6 SLAAC) lease and DNS servers; ping and DNS lookup succeed without disturbing USB NCM (`192.168.249.2`).
- **Failure Criteria:** No lease (`no-carrier` or DHCP timeout), broken default route, or DNS resolution failure.

### Stage 7 — SSH over Wi-Fi
- **Dependencies:** Stage 6; `sshd` / `dropbear` with `20-kontikios-wireless.conf`.
- **Action:** From host on the same Wi-Fi LAN, connect via `ssh -i <client_key> root@<WLAN0_IP> "uname -a && iw dev wlan0 link"`.
- **Expected Result:** Interactive SSH session and SFTP succeed over `wlan0` with key-only authentication; password login is rejected.
- **Failure Criteria:** Connection refused/timeout, packet loss, or `sshd` bound exclusively to USB NCM IP.

### Stage 8 — USB Disconnection Stability Test
- **Dependencies:** Stage 7 active.
- **Action:** Physically unplug USB cable while keeping SSH over `wlan0` active (e.g., `ping` or `journalctl -f` in SSH); wait 60 s, then reconnect USB.
- **Expected Result:** Wi-Fi SSH remains alive without dropping when USB NCM loses carrier (`DWC3` disconnect does not pull down WCN3990 rails or trigger `systemd` network teardown).
- **Failure Criteria:** `wlan0` drops on USB unplug, device reboots/hangs, or SSH fails to recover.

### Stage 9 — Bluetooth Controller Initialization (`hci_qca`)
- **Dependencies:** `CONFIG_SERIAL_MSM=y` (`SERIAL_MSM_CONSOLE=n`), `CONFIG_QCOM_BAM_DMA=y`, `CONFIG_BT_HCIUART_QCA=y`; `qca/crbtfw*.tlv` + `qca/crnv*.bin` present; `blsp2_uart1` enabled.
- **Action:**
  ```sh
  rfkill unblock bluetooth
  btmgmt info
  dmesg | grep -iE "bluetooth|hci|qca|c1af000"
  ```
- **Expected Result:** `hci_qca` sends WCN3990 power-on pulse, detects chip ROM version, raises UART to `3.2 Mbps`, downloads `crbtfw*.tlv` and `crnv*.bin`, and registers `hci0` (`Up` after `btmgmt power on`).
- **Failure Criteria:** `tx_idle` / command timeout (`-ETIMEDOUT` `-110` on `ttyHS` / serdev), `QCA Failed to request file`, or `hci0` absent.
- **BD_ADDR check:** Verify `btmgmt info` does not report a zeroed or placeholder `00:00:00:00:5a:ad` / `39:90:21:64:07:00` address (`kontikios-wireless-mac hci0` preserves factory addresses and sets a deterministic SHA-256 LAA address otherwise; never commit a device MAC or serial).

### Stage 10 — Bluetooth Discovery & Pairing
- **Dependencies:** Stage 9; `bluetoothd` (`configs/wireless/bluetooth/main.conf`) + `CONFIG_UHID=y`.
- **Action:**
  ```sh
  systemctl start bluetooth
  bluetoothctl power on
  bluetoothctl scan on   # observe nearby BLE/BR-EDR devices for 10 s, then scan off
  # Pair/connect a known test HID keyboard/peripheral and verify input events or GATT
  ```
- **Expected Result:** Discovery lists nearby devices; pairing, bonding, and HID/GATT connection succeed without UART framing errors or IBS stalls.
- **Failure Criteria:** Empty scan, UART overrun/framing errors at `3.2 Mbps`, or disconnect/crash during pairing.

- **Safety & Privacy Invariants (Run 3+):**
  - Confirm `rmtfs` opens ONLY RAM-backed `/run/rmtfs/modem_*` files (`ls -l /proc/$(pgrep -x rmtfs)/fd` shows zero `/dev/mmcblk*` partition handles).
  - Confirm `systemctl stop kontikios-wireless-radio.service` only soft-blocks `wifi` + `bluetooth`, unbinds `18800000.wifi`, and stops `4080000.remoteproc` without disabling regulators shared by display/eMMC/USB (`l6`/`l9`/`l13` stay refcounted if another consumer holds them).
  - Verify cross-reboot MAC stability by comparing Boot 1 vs Boot 2 MAC equality in memory without printing raw `/sys/devices/soc0/serial_number`, `androidboot.serialno`, or derived MACs into saved evidence logs.

### Stage 11 — Suspend/Resume & Power Consumption Baseline
- **Dependencies:** Stages 1–10; battery operation (USB unplugged after triggering, or inline current meter); `90-wcn3990-pm.rules` (`power_save on`).
- **Action:**
  1. Confirm `iw dev wlan0 get power_save` reports `Power save: on`.
  2. Measure idle/connected current with Wi-Fi on, Wi-Fi off (`rfkill block wifi`), and BT off (`AutoEnable=false`).
  3. Trigger `systemctl suspend` (`s2idle`) with wakeup timer (`rtcwake -m mem -s 15` or power key) and check `dmesg` + Wi-Fi/BT recovery after resume.
- **Expected Result:** System suspends and resumes cleanly; `ath10k_snoc` and `hci_qca` re-synchronize or stay functional after resume without SMMU faults or `900E` crash dumps; power-save reduces idle battery draw compared to `power_save off`.
- **Failure Criteria:** Suspend vetoed by wakelock, hang on resume, `ath10k` QMI/firmware crash on resume, or `hci0` unresponsive after resume.
