#!/usr/bin/env python3
"""Offline unit tests for KontikiOS WCN3990 wireless integration configs."""

from __future__ import annotations

import os
import pathlib
import subprocess
import tempfile
import unittest

WIRELESS_DIR = pathlib.Path(__file__).resolve().parent.parent
BIN_DIR = WIRELESS_DIR / "bin"
SYSTEMD_DIR = WIRELESS_DIR / "systemd" / "system"


class WirelessIntegrationTests(unittest.TestCase):
    def test_shell_and_perl_syntax(self) -> None:
        diag = BIN_DIR / "kontikios-qrtr-diag-sink"
        subprocess.run(["perl", "-c", str(diag)], check=True, capture_output=True, text=True)
        res = subprocess.run([str(diag), "--self-test"], check=True, capture_output=True, text=True)
        self.assertIn("self-test OK", res.stdout)

        for name in ("kontikios-wireless-mac", "kontikios-wireless-ctl"):
            subprocess.run(["sh", "-n", str(BIN_DIR / name)], check=True, capture_output=True, text=True)

    def test_mac_preserve_and_deterministic_laa(self) -> None:
        mac_tool = BIN_DIR / "kontikios-wireless-mac"
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            sysfs = root / "sys"
            etc = root / "etc"
            state = root / "state"
            (sysfs / "devices" / "soc0").mkdir(parents=True)
            (sysfs / "class" / "net" / "wlan0").mkdir(parents=True)
            (sysfs / "class" / "bluetooth" / "hci0").mkdir(parents=True)
            etc.mkdir(parents=True)

            (sysfs / "devices" / "soc0" / "serial_number").write_text("12345678\n")
            (etc / "machine-id").write_text("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n")

            env = os.environ.copy()
            env.update(
                {
                    "KONTIKIOS_SYSFS_ROOT": str(sysfs),
                    "KONTIKIOS_STATE_DIR": str(state),
                    "KONTIKIOS_ETC_DIR": str(etc),
                    "KONTIKIOS_MAC_DRY_RUN": "1",
                }
            )

            # 1. Preserve valid factory wlan0 MAC when addr_assign_type == 0
            (sysfs / "class" / "net" / "wlan0" / "addr_assign_type").write_text("0\n")
            (sysfs / "class" / "net" / "wlan0" / "address").write_text("14:ab:c5:11:22:33\n")
            out = subprocess.check_output([str(mac_tool), "wlan0"], env=env, text=True).strip()
            self.assertEqual(out, "wlan0 preserve 14:ab:c5:11:22:33")

            # 2. Random addr_assign_type=1 derives deterministic LAA unicast MAC
            (sysfs / "class" / "net" / "wlan0" / "addr_assign_type").write_text("1\n")
            out_w = subprocess.check_output([str(mac_tool), "wlan0"], env=env, text=True).strip()
            self.assertTrue(out_w.startswith("wlan0 derived "), out_w)
            self.assertNotIn("12345678", out_w)
            w_mac = out_w.split()[-1]
            self.assertEqual(int(w_mac.split(":")[0], 16) & 0x03, 0x02)

            # 3. Missing/placeholder hci0 public-address derives distinct LAA MAC
            btmgmt_mock = root / "btmgmt.txt"
            btmgmt_mock.write_text(
                "hci0:\tPrimary controller\n"
                "\taddr 00:00:00:00:5A:AD version 9 manufacturer 29 class 0x000000\n"
                "\tmissing options: public-address\n"
            )
            env["KONTIKIOS_BTMGMT_INFO_FILE"] = str(btmgmt_mock)
            out_b = subprocess.check_output([str(mac_tool), "hci0"], env=env, text=True).strip()
            self.assertTrue(out_b.startswith("hci0 derived "), out_b)
            b_mac = out_b.split()[-1]
            self.assertEqual(int(b_mac.split(":")[0], 16) & 0x03, 0x02)
            self.assertNotEqual(w_mac, b_mac)

            # 4. Valid factory hci0 public address is preserved
            btmgmt_mock.write_text(
                "hci0:\tPrimary controller\n"
                "\taddr 20:54:fa:12:34:56 version 9 manufacturer 29 class 0x000000\n"
                "\tcurrent settings: powered bondable ssp br/edr le\n"
            )
            out_bp = subprocess.check_output([str(mac_tool), "hci0"], env=env, text=True).strip()
            self.assertEqual(out_bp, "hci0 preserve 20:54:fa:12:34:56")

            # 5. Fallback to /etc/machine-id when soc0/serial_number is absent
            state2 = root / "state2"
            (sysfs / "devices" / "soc0" / "serial_number").unlink()
            env_mid = env.copy()
            env_mid["KONTIKIOS_STATE_DIR"] = str(state2)
            out_mid1 = subprocess.check_output([str(mac_tool), "wlan0"], env=env_mid, text=True).strip()
            out_mid2 = subprocess.check_output([str(mac_tool), "wlan0"], env=env_mid, text=True).strip()
            self.assertTrue(out_mid1.startswith("wlan0 derived "), out_mid1)
            self.assertEqual(out_mid1, out_mid2)

            # 6. Missing seed without cached state fails non-zero
            state3 = root / "state3"
            (etc / "machine-id").unlink()
            env_noseed = env.copy()
            env_noseed["KONTIKIOS_STATE_DIR"] = str(state3)
            proc = subprocess.run([str(mac_tool), "wlan0"], env=env_noseed, capture_output=True, text=True)
            self.assertNotEqual(proc.returncode, 0)

    def _populate_mock_ctl_env(self, root: pathlib.Path) -> tuple[pathlib.Path, pathlib.Path, dict[str, str]]:
        sysfs = root / "sys"
        fw = root / "fw"
        etc = root / "etc"
        state = root / "state"
        log_file = root / "ctl.log"

        for rel in (
            "qca/crbtfw21.tlv",
            "qca/crnv21.bin",
            "qcom/sdm636/onyx/kontiki2/mba.mbn",
            "qcom/sdm636/onyx/kontiki2/modem.mdt",
            "ath10k/WCN3990/hw1.0/onyx_kontiki2/board-2.bin",
            "wlanmdsp.mbn",
        ):
            p = fw / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_bytes(b"stub")

        qca_drv = sysfs / "bus" / "serial" / "drivers" / "hci_uart_qca"
        qca_drv.mkdir(parents=True)
        (qca_drv / "serial0-0").mkdir()
        (qca_drv / "unbind").write_text("")
        (qca_drv / "bind").write_text("")

        (sysfs / "class" / "bluetooth" / "hci0").mkdir(parents=True)
        (sysfs / "class" / "bluetooth" / "hci0" / "address").write_text("00:00:00:00:5a:ad\n")

        rproc = sysfs / "devices" / "platform" / "soc" / "4080000.remoteproc" / "remoteproc" / "remoteproc0"
        rproc.mkdir(parents=True)
        (rproc / "state").write_text("offline\n")
        (rproc / "coredump").write_text("enabled\n")
        rproc_cls = sysfs / "class" / "remoteproc"
        rproc_cls.mkdir(parents=True)
        (rproc_cls / "remoteproc0").symlink_to(rproc)
        (rproc / "device").symlink_to(sysfs / "devices" / "platform" / "soc" / "4080000.remoteproc")

        ath_drv = sysfs / "bus" / "platform" / "drivers" / "ath10k_snoc"
        ath_drv.mkdir(parents=True)
        (ath_drv / "18800000.wifi").mkdir()
        (ath_drv / "unbind").write_text("")
        (ath_drv / "bind").write_text("")

        (sysfs / "devices" / "soc0").mkdir(parents=True)
        (sysfs / "devices" / "soc0" / "serial_number").write_text("99998888\n")
        etc.mkdir(parents=True)

        env = os.environ.copy()
        env.update(
            {
                "KONTIKIOS_SYSFS_ROOT": str(sysfs),
                "KONTIKIOS_FW_DIR": str(fw),
                "KONTIKIOS_STATE_DIR": str(state),
                "KONTIKIOS_ETC_DIR": str(etc),
                "KONTIKIOS_MAC_TOOL": str(BIN_DIR / "kontikios-wireless-mac"),
                "KONTIKIOS_MAC_DRY_RUN": "1",
                "KONTIKIOS_CTL_DRY_RUN": "1",
                "KONTIKIOS_CTL_LOG": str(log_file),
                "KONTIKIOS_SKIP_QRTR_WAIT": "1",
                "KONTIKIOS_WAIT_SECS": "1",
            }
        )
        return sysfs, log_file, env

    def test_ctl_up_and_down_ordering(self) -> None:
        ctl = BIN_DIR / "kontikios-wireless-ctl"
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            sysfs, log_file, env = self._populate_mock_ctl_env(root)

            # Simulate unpatched BT ROM version 8 -> triggers serial0-0 reinit even if address is non-zero
            btmgmt_file = root / "btmgmt_ctl.txt"
            btmgmt_file.write_text("hci0:\tPrimary controller\n\taddr 02:11:22:33:44:55 version 8 manufacturer 29 class 0x000000\n")
            env["KONTIKIOS_BTMGMT_INFO_FILE"] = str(btmgmt_file)

            res_up = subprocess.run([str(ctl), "up"], env=env, check=True, capture_output=True, text=True)
            self.assertIn("reinitializing serial0-0", res_up.stderr)
            lines = log_file.read_text().splitlines()
            expected = [
                f"write {sysfs}/bus/serial/drivers/hci_uart_qca/unbind <= serial0-0",
                f"write {sysfs}/bus/serial/drivers/hci_uart_qca/bind <= serial0-0",
                f"write {sysfs}/class/remoteproc/remoteproc0/state <= start",
                f"write {sysfs}/bus/platform/drivers/ath10k_snoc/unbind <= 18800000.wifi",
                f"write {sysfs}/bus/platform/drivers/ath10k_snoc/bind <= 18800000.wifi",
            ]
            self.assertEqual(lines, expected)

            # Simulate already initialized state (BT version 9 + valid MAC) -> no redundant rebinds/starts
            log_file.unlink()
            btmgmt_file.write_text("hci0:\tPrimary controller\n\taddr 02:11:22:33:44:55 version 9 manufacturer 29 class 0x000000\n")
            (sysfs / "class" / "bluetooth" / "hci0" / "address").write_text("02:11:22:33:44:55\n")
            (sysfs / "class" / "net" / "wlan0").mkdir(parents=True)
            (sysfs / "class" / "net" / "wlan0" / "addr_assign_type").write_text("0\n")
            (sysfs / "class" / "net" / "wlan0" / "address").write_text("14:ab:c5:11:22:33\n")
            (sysfs / "class" / "remoteproc" / "remoteproc0" / "state").write_text("running\n")
            subprocess.run([str(ctl), "up"], env=env, check=True, capture_output=True, text=True)
            self.assertFalse(log_file.exists())

            # Simulate running state for clean down
            subprocess.run([str(ctl), "down"], env=env, check=True, capture_output=True, text=True)
            down_lines = log_file.read_text().splitlines()
            self.assertEqual(
                down_lines,
                [
                    f"write {sysfs}/bus/platform/drivers/ath10k_snoc/unbind <= 18800000.wifi",
                    f"write {sysfs}/class/remoteproc/remoteproc0/coredump <= disabled",
                    f"write {sysfs}/class/remoteproc/remoteproc0/state <= stop",
                ],
            )

    def test_ctl_fails_on_missing_firmware(self) -> None:
        ctl = BIN_DIR / "kontikios-wireless-ctl"
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            _, _, env = self._populate_mock_ctl_env(root)
            (root / "fw" / "wlanmdsp.mbn").unlink()
            proc = subprocess.run([str(ctl), "up"], env=env, capture_output=True, text=True)
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn("wlanmdsp.mbn", proc.stderr)

    def test_systemd_units_and_modprobe_policy(self) -> None:
        rmtfs = (SYSTEMD_DIR / "rmtfs-ro.service").read_text()
        exec_lines = [line for line in rmtfs.splitlines() if line.startswith("ExecStart=")]
        self.assertEqual(exec_lines, ["ExecStart=/usr/bin/rmtfs -o /run/rmtfs -s"])
        self.assertIn("Before=kontikios-wireless-radio.service", rmtfs)

        diag = (SYSTEMD_DIR / "kontikios-qrtr-diag-sink.service").read_text()
        self.assertIn("ExecStart=/usr/local/sbin/kontikios-qrtr-diag-sink", diag)
        self.assertIn("Before=kontikios-wireless-radio.service", diag)

        tqftp = (SYSTEMD_DIR / "tqftpserv.service.d" / "10-kontikios.conf").read_text()
        self.assertIn("mkdir -p /tmp/tqftpserv", tqftp)
        self.assertIn("Before=kontikios-wireless-radio.service", tqftp)

        radio = (SYSTEMD_DIR / "kontikios-wireless-radio.service").read_text()
        self.assertIn("Requires=rmtfs-ro.service tqftpserv.service kontikios-qrtr-diag-sink.service", radio)
        self.assertIn("Before=bluetooth.service iwd.service wpa_supplicant@wlan0.service", radio)
        self.assertNotIn("network-pre.target", radio)
        self.assertIn("TimeoutStartSec=90", radio)
        self.assertIn("ExecStart=/usr/local/sbin/kontikios-wireless-ctl up", radio)
        self.assertIn("ExecStop=/usr/local/sbin/kontikios-wireless-ctl down", radio)

        iwd_dropin = (SYSTEMD_DIR / "iwd.service.d" / "10-kontikios.conf").read_text()
        self.assertIn("Before=\n", iwd_dropin)
        self.assertIn("After=kontikios-wireless-radio.service", iwd_dropin)

        modprobe = (WIRELESS_DIR / "modprobe.d" / "ath10k-kontiki2.conf").read_text()
        self.assertIn("blacklist ath10k_snoc", modprobe)
        self.assertIn("blacklist hci_uart", modprobe)

        iwd_conf = (WIRELESS_DIR / "iwd" / "main.conf").read_text()
        self.assertIn("AddressRandomization=disabled", iwd_conf)
        self.assertNotIn("AddressRandomization=once", iwd_conf)

        ctl_src = (BIN_DIR / "kontikios-wireless-ctl").read_text()
        self.assertIn("rfkill block wifi bluetooth", ctl_src)
        self.assertNotIn("rfkill block all", ctl_src)


if __name__ == "__main__":
    unittest.main()
