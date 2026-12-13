# Kon-Tiki 2 — Wireless Firmware Requirements & Licensing

> [!IMPORTANT]
> **Privacy & Redistribution Boundary:**
> Never commit proprietary vendor firmware (`LICENSE_RESTRICTED`), device calibration
> blobs (`bt_nv.bin`, `.bt_nv.bin`, `WCNSS_qcom_wlan_nv.bin`), per-unit MAC addresses,
> or raw partition dumps (`modemst1`, `modemst2`, `fsg`, `fsc`, `persist`, `onyxconfig`)
> to Git repositories.

---

## 1. Exact Required Firmware Set (Linux 6.12 Mainline)

| Subsystem | Kernel Path under `/lib/firmware/` | Origin | Purpose & Verification |
|---|---|---|---|
| **Modem DSP (MSS)** | `qcom/sdm636/onyx/kontiki2/mba.mbn` | Device `modem` partition (`firmware_mnt/image/mba.mbn`) | Modem Boot Authenticator loaded by `qcom_q6v5_mss` (`VERIFIED_SOURCE`) |
| **Modem DSP + WLAN FW** | `qcom/sdm636/onyx/kontiki2/modem.mdt` + `modem.b00..modem.bNN` | Device `modem` partition (`firmware_mnt/image/modem.*`) | Split-ELF Hexagon MPSS image hosting `msm/modem/wlan_pd` (`VERIFIED_SOURCE`) |
| **ath10k Metadata** | `ath10k/WCN3990/hw1.0/firmware-5.bin` | `linux-firmware` (`60` B IE file) | Provides `ATH10K_FW_FEATURE_NON_BMI` flag required by `ath10k_core_fetch_firmware_files()` (`VERIFIED_SOURCE`) |
| **WLAN Board Data (BDF)** | `ath10k/WCN3990/hw1.0/onyx_kontiki2/board-2.bin` *(or `board.bin`)* | Packaged from device `modem` partition (`bdwlan.*`) | RF/XO/antenna calibration for Kon-Tiki 2 (`firmware-name = "onyx_kontiki2"`) (`VERIFIED_SOURCE`) |
| **Bluetooth Rampatch** | `qca/crbtfw21.tlv` *or* `qca/crbtfw32.tlv` | Device `bluetooth` partition *or* `linux-firmware` | WCN3990 BT firmware patch selected by runtime `rom_ver` (`0x21` / `0x32`) (`VERIFIED_SOURCE`) |
| **Bluetooth NVM Config** | `qca/crnv21.bin` *or* `qca/crnv32.bin` | Device `bluetooth` partition *or* `linux-firmware` | WCN3990 BT NVM settings matching `rom_ver` (`VERIFIED_SOURCE`) |
| **Regulatory Database** | `regulatory.db` + `regulatory.db.p7s` | Debian `wireless-regdb` package | Kernel `cfg80211` country/channel/TX-power regulatory enforcement (`VERIFIED_SOURCE`) |

> [!NOTE]
> `ath10k/WCN3990/hw1.0/wlanmdsp.mbn` (used on platforms like SDM845 that split WLAN firmware out of MPSS via a `wifi-firmware` DT subnode) is **not** loaded by `ath10k_snoc` on SDM636 when `wifi-firmware` is absent (`ar_snoc->use_tz = true` in `snoc.c:1612`); WLAN firmware resides inside `modem.mdt` + `modem.b*` booted by `remoteproc_mss`.

---

## 2. Official OTA (`update.upx`) vs. `linux-firmware` Comparison

Offline decryption and inspection of the official public Kon-Tiki 2 OTA (`update.upx`, build `13752`, `1,933,152,345` B) established:

| Artifact | Present in Official `13752` OTA? | Present in `linux-firmware`? | Usability in KontikiOS (Linux 6.12) |
|---|---|---|---|
| `modem` partition (`mba.mbn`, `modem.mdt`/`b*`, `bdwlan.*`) | **No** (OTA omits `modem`) | `wlanmdsp.mbn` only (SDM845); **no SDM636 `modem.*` and no Kon-Tiki 2 BDF** | Must be extracted read-only from the owner's device `modem` partition (VFAT) |
| `bluetooth` partition (`crbtfw*.tlv`, `crnv*.bin`) | **No** (OTA omits `bluetooth`) | **Yes** (`crbtfw21.tlv`, `crnv21.bin`, `crbtfw32.tlv`, `crnv32.bin`) | Prefer device `bluetooth` partition files first; `linux-firmware` files are redistributable fallback |
| `ath10k/WCN3990/hw1.0/firmware-5.bin` | **No** (Android uses `qca_cld3_wlan.ko`) | **Yes** (`60` B `QCA-ATH10K` metadata header) | **Required** from `linux-firmware` |
| `ath10k/WCN3990/hw1.0/board-2.bin` | **No** | Yes, but **incompatible** (generic `qmi-board-id=ff` is SDM845 calibration; no `onyx_kontiki2` entry) | **Do not use** `linux-firmware` `board-2.bin`; package device `bdwlan.*` with `pack_ath10k_bdf.py` |
| `vendor/etc/wifi/WCNSS_qcom_cfg.ini` | **Yes** (`11,759` B in `vendor.new.dat.br`) | No | `qcacld-3.0` INI only (`mac80211`/`ath10k` ignores it) |
| `vendor/lib/modules/qca_cld3_wlan.ko` | **Yes** (`9,056,838` B in `vendor.new.dat.br`) | No | Android `4.4.194` out-of-tree driver; unusable on Linux `6.12` |

### Why Automatic OTA-Only Firmware Extraction Is Not Possible

Because the official ONYX Kon-Tiki 2 OTA (`update.upx`) only ships `system`, `vendor`, `boot`, `persist`, `xbl`, `abl`, `pmic`, and `rpm` — and **excludes `modem`, `bluetooth`, and `dsp`** — a fully automated firmware extractor cannot recover the required `mba.mbn`, `modem.mdt`/`b*`, `bdwlan.*`, or stock `crbtfw*`/`crnv*` from `update.upx` alone.

**Supported extraction paths for owners:**
1. **From owner's existing EDL backup** (`modem` and `bluetooth` VFAT partition images) using `hw-discovery/tools/wireless/extract_ota_wireless.py` + `pack_ath10k_bdf.py`.
2. **Read-only on-device copy** from `modem` (`vfat`) and `bluetooth` (`vfat`) when mounted read-only, followed by `check_firmware_manifest.py` verification.

---

## 3. Board Data (`bdwlan.*`), NVRAM, and Per-Device Calibration

- **Wi-Fi BDF (`bdwlan.*`)**: On stock Android, `cnss-daemon` searches `/vendor/firmware_mnt/image/` for `bdwlan.b%02x`, `bdwlan.%03x`, or `bdwlan.bin` matching the hardware `board_id` reported by QMI `WLFW_CAP_RESP_V01`. On mainline `ath10k_snoc`, `ath10k_qmi_fetch_board_file()` searches `ath10k/WCN3990/hw1.0/<firmware-name>/board-2.bin` (with `firmware-name = "onyx_kontiki2"`), looking up `bus=snoc,qmi-board-id=<hex>,qmi-chip-id=<hex>,variant=<dt_variant>` and falling back to `board-snoc-18800000.wifi.bin` or `board.bin` via Board API 1.
- **Per-unit calibration & MACs (DO NOT SHARE)**:
  - `modemst1`, `modemst2`, `fsg`, `fsc` (EFS NV/RF calibration), `persist` (`WCNSS_qcom_wlan_nv.bin`, `.bt_nv.bin`), and `onyxconfig` are **per-device** and must never be committed or redistributed.
  - Mainline `hci_qca` / `btqca` does not read `.bt_nv.bin`; if the WCN3990 BT OTP/NVM lacks a programmed public address or reports a default address, `qca_check_bdaddr()` flags `HCI_QUIRK_USE_BDADDR_PROPERTY` (configured in userspace via `btmgmt public-addr` or DT `local-bd-address` locally on the device).
  - Note that `WCNSS_qcom_cfg.ini` in `vendor.img` contains static Qualcomm reference MAC placeholders (`000AF58989FF..FC`) used only until NV items load; `extract_ota_wireless.py` redacts `Intf*MacAddress` lines automatically.

---

## 4. Licensing & Distribution Restrictions

| Component | License Status | Distribution Policy for KontikiOS |
|---|---|---|
| `linux-firmware` (`firmware-5.bin`, `qca/crbtfw*.tlv`, `qca/crnv*.bin`) | `LicenseRef-LICENSE.QualcommAtheros_ath10k` / `LicenseRef-LICENSE.qcom` (non-free redistributable binary license; requires verbatim license + `NOTICE.qca`/`notice.txt_wlanmdsp`, prohibits reverse engineering/modification) | Install via Debian `firmware-atheros` / `firmware-qcom-soc` (`non-free-firmware`) or mirror upstream `linux-firmware` with license/notice files intact |
| Device `modem` & `bluetooth` partition files (`mba.mbn`, `modem.mdt`/`b*`, `bdwlan.*`) | Proprietary vendor firmware (`LICENSE_RESTRICTED`, no public redistribution grant) | **Do not redistribute or commit**; owner extracts locally from their own Kon-Tiki 2 `modem`/`bluetooth` partitions |
| `wireless-regdb` (`regulatory.db`) | ISC License (DFSG-free) | Standard Debian `wireless-regdb` package |
| Host tools (`tools/wireless/*.py`) | MIT License | Committed in `KontikiOS/hw-discovery` |
