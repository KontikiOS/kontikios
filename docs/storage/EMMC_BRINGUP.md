# KontikiOS — SDM636 eMMC Bring-Up & Hardware Mapping

> [!IMPORTANT]
> **Verification boundary:** Hardware facts from the factory DTB (`konos-stock-boot-dtb.dts`) and live M0/EDL checks (`DX68MB`) are **`VERIFIED_DEVICE`** / **`VERIFIED_SOURCE`**. Upstream Linux `6.12.0` driver, clock, regulator, interconnect, power-domain, and pinctrl behavior is **`VERIFIED_SOURCE`**. The `CONFIG_MMC_RO_GUARD` kernel `Image` (`7.4 MiB`) and `sdm636-onyx-kontiki2-emmc-ro.dtb` (`45 KiB`) **compiled cleanly** with `LLVM=1`, but **have not yet been booted on physical Kon-Tiki 2 hardware (`UNVERIFIED` on device)**.

---

## 1. Factory DTB vs. Mainline Linux 6.12 Mapping

The stock Kon-Tiki 2 boot DTB (`hw-discovery/artifacts/analysis/konos-stock-boot-dtb.dts`) exposes two SDHCI controllers:
- **`sdhci@c0c4000` (`status = "okay"`):** 8-bit non-removable eMMC (Samsung `DX68MB`, `61,071,360` × `512` B sectors).
- **`sdhci@c084000` (`status = "disabled"`):** 4-bit microSD (`cd-gpios = <tlmm 54 1>`), unused on Kon-Tiki 2 (`sdhc_2` stays disabled).

### Side-by-Side Subsystem Comparison

| Property / Subsystem | Stock Kon-Tiki 2 DTB (`konos-stock-boot-dtb.dts`) | Mainline Linux `6.12.0` (`sdm630.dtsi` + `sdhci-msm.c`) | Action / Status |
|---|---|---|---|
| **Node & Compatible** | `sdhci@c0c4000`: `"qcom,sdhci-msm-v5"` | `sdhc_1: mmc@c0c4000`: `"qcom,sdm630-sdhci", "qcom,sdhci-msm-v5"` | `sdhci_msm_v5_var` (`mci_removed=true`) matches in `sdhci-msm.c:2312` |
| **MMIO Regions** | `0xc0c4000` (`hc_mem`), `0xc0c5000` (`cmdq_mem`); separate `sdcc1ice@c0c8000` (`qcom,ice`) | `hc` (`0x0c0c4000`), `cqhci` (`0x0c0c5000`), `ice` (`0x0c0c8000`) in `sdm630.dtsi:1422-1425` | Unified node; keep `CONFIG_MMC_CRYPTO=n` initially to avoid SCM ICE calls |
| **Interrupts** | `GIC_SPI 110` (`hc_irq`), `GIC_SPI 112` (`pwr_irq`) | Identical (`GIC_SPI 110`, `GIC_SPI 112`) | Inherited from `sdm630.dtsi` |
| **Bus Width & Type** | `qcom,bus-width = <8>`, `qcom,nonremovable` | `bus-width = <8>`, `non-removable` | Inherited from `sdm630.dtsi` |
| **Speed Modes** | `"HS400_1p8v"`, `"HS200_1p8v"`, `"DDR_1p8v"` | `mmc-ddr-1_8v; mmc-hs200-1_8v; mmc-hs400-1_8v; mmc-hs400-enhanced-strobe;` | Set in board DTS (`sdm636-onyx-kontiki2-emmc-ro.dts`) |
| **CQE (Command Queue)** | `cmdq_mem` present | Optional `supports-cqe;` (`sdhci_msm_cqe_add_host`) | Omit `supports-cqe` during initial read-only bring-up (`INFERRED` simpler init); test later |
| **Clocks** | `gcc` `iface_clk` (`0x5a`), `core_clk` (`0x5b`), `ice_core_clk` (`0x5c`); `qcom,clk-rates` up to `384 MHz` | `GCC_SDCC1_AHB_CLK` (`iface`), `GCC_SDCC1_APPS_CLK` (`core`), `xo_board` (`xo`), `GCC_SDCC1_ICE_CORE_CLK` (`ice`) | Provided by `CONFIG_SDM_GCC_660=y` and `sdm630.dtsi:1431-1435` |
| **Interconnects** | `qcom,msm-bus` `"sdhc1"` (`9` cases, `2` paths) | `interconnects = <&a2noc 2 &a2noc 10>, <&gnoc 0 &cnoc 27>;` (`sdhc-ddr`, `cpu-sdhc`) | Provided by `CONFIG_INTERCONNECT_QCOM_SDM660=y` (already in `mainline-probe.config`) |
| **Power Domains & OPP** | `qcom,devfreq` / bus-bw vectors | `power-domains = <&rpmpd SDM660_VDDCX>;` + `sdhc1_opp_table` (`50`, `100`, `384 MHz` → `low_svs`, `svs`, `nom`) | **Critical Kconfig trap:** requires `CONFIG_PM_OPP=y` (via `CONFIG_PM_DEVFREQ=y`) + `CONFIG_QCOM_RPMPD=y` |
| **VCC (`vmmc-supply`)** | `pm660l_l4`: `2.950–3.300 V` (requests `2.950 V`, `200–570,000 uA`) | `vreg_l4b_2p95` (`pm660l` `l4`, `pm660_pldo660` 8 mV step, parent `vdd_l4_l6 = &vreg_bob`) | Missing in `sdm636-onyx-kontiki2-review.dts`; added (`2.944–2.952 V`, `200–570,000 uA`) |
| **VCCQ (`vqmmc-supply`)** | `pm660_l8`: `1.750–1.900 V` (requests `1.800 V`, `200–325,000 uA`, `always-on`/`lpm-sup`) | `vreg_l8a_1p8` (`pm660` `l8`, `pm660_ht_lvpldo`, parent `vdd_l8_l9_l10_l11_l12_l13_l14 = &vreg_s4a_2p04`) | Missing in `sdm636-onyx-kontiki2-review.dts`; added (`1.750–1.800 V`, `325 mA` load) |
| **Pinctrl** | `sdc1_clk` (`16 mA` active / `2 mA` sleep, `bias-disable`), `sdc1_cmd`/`data` (`10 mA` / `2 mA`, `pull-up`), `sdc1_rclk` (`pull-down`) | `sdc1_state_on` / `sdc1_state_off` in `sdm630.dtsi:922-970` | **Exact match** (`16/10/10` mA on, `2/2/2` mA off, identical pulls) |

---

## 2. Critical Kernel Dependency Findings (`VERIFIED_SOURCE`)

### 2.1 Hidden `CONFIG_PM_OPP` Dependency in `sdhci-msm.c`
In Linux `6.12`, `drivers/mmc/host/sdhci-msm.c:2482-2495` calls:
- `dev_pm_opp_of_find_icc_paths(&pdev->dev, NULL)`
- `devm_pm_opp_set_clkname(&pdev->dev, "core")`
- `devm_pm_opp_of_add_table(&pdev->dev)`

When `CONFIG_PM_OPP` is **disabled** (as in the baseline M2/M3 RAM-only `.config`), the stub definitions in `include/linux/pm_opp.h:487-564` return **`-EOPNOTSUPP` (`-95`)**, causing `sdhci_msm_probe()` to fail immediately before clocks or regulators are even configured. `CONFIG_MMC_SDHCI_MSM` does **not** `select PM_OPP` in `drivers/mmc/host/Kconfig`. Enabling `CONFIG_PM_DEVFREQ=y` in `emmc-ro.config` cleanly selects `CONFIG_PM_OPP=y`.

### 2.2 Regulator Step Alignment & Missing Nodes
- In `drivers/regulator/qcom_smd-regulator.c:897-914`, `pm660l` `l4` (`pm660_pldo660`) steps in `8 mV` increments starting from `1,504,000 uV` (`2,944,000` and `2,952,000` are exact steps; `2,950,000` is between steps) and requires `vdd_l4_l6-supply = <&vreg_bob>`.
- `pm660` `l8` (`pm660_ht_lvpldo`) requires `vdd_l8_l9_l10_l11_l12_l13_l14-supply = <&vreg_s4a_2p04>` (already present in `sdm636-onyx-kontiki2-review.dts`), and `1,800,000 uV` is an exact step (`1,504,000 + 37 × 8,000`).

### 2.3 `CONFIG_MMC_BLOCK_MINORS=64`
The Kon-Tiki 2 GPT defines **48 partitions** on `mmcblk0`. `emmc-ro.config` sets `CONFIG_MMC_BLOCK_MINORS=64` (instead of Kconfig default `8`) so all partitions receive deterministic minors without minor-space exhaustion.

---

## 3. Dependency Analysis on Current TLMM / GPIO Limitation

The current RAM-only DTS (`kernel/tools/boot/sdm636-onyx-kontiki2-review.dts:139-142`) keeps all 114 standard TLMM GPIOs masked:

```dts
&tlmm {
	gpio-reserved-ranges = <0 114>;
};
```

**Why eMMC (`sdhc_1`) works cleanly WITHOUT lifting `gpio-reserved-ranges = <0 114>` (`VERIFIED_SOURCE`):**
1. **SDC1 pins are outside `ngpios = 114`:** In `drivers/pinctrl/qcom/pinctrl-sdm660.c:208-214, 334-337, 1393-1399, 1421`, `sdm660_pinctrl.ngpios = 114` covers `GPIO_0..GPIO_113`, while `sdc1_clk` (`114`), `sdc1_cmd` (`115`), `sdc1_data` (`116`), and `sdc1_rclk` (`120`) are dedicated `SDC_QDSD_PINGROUP` register groups (`0x9a000` in the `SOUTH` tile).
2. **`gpio-reserved-ranges` only masks `gpiolib` (`gc->valid_mask`):** `drivers/gpio/gpiolib.c:626-660` clears bits `0..113` in `gc->valid_mask`, preventing `msm_gpio_get_direction()` reads and `gpiod_get()` calls on GPIOs `0..113`. It **does not** restrict `msm_pinconf_ops.pin_config_group_set` (`msm_config_group_set()` in `pinctrl-msm.c:434-558`), which programs `sdc1_state_on` and `sdc1_state_off`.
3. **No GPIO dependencies on `sdhc_1`:** eMMC is `non-removable` (no `cd-gpios` or `wp-gpios`), and both power rails (`pm660l_l4`, `pm660_l8`) are RPM-SMD regulators controlled over SMD/RPM rather than GPIO-controlled regulators.
4. **Contrast with `sdhc_2`:** MicroSD (`sdhc_2`) uses `cd-gpios = <tlmm 54 1>` (which falls inside `0..113`), but `sdhc_2` does not exist on Kon-Tiki 2 and remains `status = "disabled"`.

---

## 4. Isolated Artifacts & Compilation Verification

In the isolated `KontikiOS/kernel` worktree (`storage-bringup` branch):
- `tools/boot/patches/0001-mmc-add-fail-closed-read-only-guard.patch`: Linux `6.12.0` patch adding `CONFIG_MMC_RO_GUARD` / `CONFIG_MMC_RO_GUARD_DEFAULT` (`mmc_core.ro_guard=1`).
- `tools/boot/sdm636-onyx-kontiki2-emmc-ro.dts` & `tools/boot/patches/0002-kontiki2-emmc-ro-dts.patch`: Isolated eMMC read-only DTS preserving `gpio-reserved-ranges = <0 114>` and keeping `mdss`, `sdhc_2`, `adreno_gpu`, `venus`, and remoteprocs disabled.
- `tools/boot/emmc-ro.config`: Kconfig fragment enabling `MMC_SDHCI_MSM`, `MMC_RO_GUARD`, `MMC_RO_GUARD_DEFAULT`, `MMC_BLOCK_MINORS=64`, `PM_DEVFREQ` (`PM_OPP`), and `EXT4_FS` with `MMC_CRYPTO`, `DRM`, and `FB` disabled.

### Build Verification Result (`VERIFIED_SOURCE` — Host Compilation Only)
- Built against Linux `6.12.0` (`ARCH=arm64 LLVM=1`, Clang/LLD 23.1.5) merging `mainline-probe.config` + `trixie-ram.config` + `emmc-ro.config`:
  - `arch/arm64/boot/Image`: `7.4 MiB`, exit code `0`, **zero errors and zero warnings** in `drivers/mmc/`.
  - `sdm636-onyx-kontiki2-emmc-ro.dtb`: `45 KiB`, compiled cleanly via `clang -E` + `dtc` (verified `mmc@c0c4000`, `l4`, `l8`, and `pinctrl@3100000` `gpio-reserved-ranges = <0x00 0x72>` in decompiled output).
  - Existing `tools/boot` Python unit tests (`5` tests): `OK`.
- **Not yet tested on physical hardware (`UNVERIFIED`):** Live `fastboot boot` of this kernel/DTB on Kon-Tiki 2 requires explicit owner authorization outside this offline task.
