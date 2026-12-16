# Validation record

## Published v0.1.0-rc.20

[RC20](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.20) was published from `25c6f68498dcf1e45da9f4e1635ad05ba88e0940`.
[All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49716293722). CI_VERIFIED workspace totals were
[228 on Windows](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49716293722/job/153148718475) and
[218 on Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49716293722/job/153148718951). The [artifact audit](validation/rc20-artifact-audit.json)
matched 200 source blobs, 69 ZIP members, the tag and four published digests.

The dual_interrupt_clock_comparison test measured 400.0 Hz per client on both runners.
The previous Tokio interval measured 65.5 Hz on Windows and 400.2 Hz on Linux.
Each runner observed 804 IMU-enabled reports per virtual device, with all left gyro
samples zero and all right samples nonzero using synthetic input. RC20 physical
controllers, radio recovery, magnetic calibration and Steam behavior remain NOT_RUN.

## Published v0.1.0-rc.19

[RC19](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.19) was published from `b310d4cba5e48933832551e87410ebb290a50b0d`.
[All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49697269492). CI_VERIFIED workspace totals were
[223 on Windows](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49697269492/job/153085563578) and
[213 on Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49697269492/job/153085563159). The [artifact audit](validation/rc19-artifact-audit.json)
matched 198 source blobs, 69 ZIP members, the tag and four public digests.

### Interrupt pacing

The separate dual_interrupt_clock_comparison run measured the previous Tokio interval alone over two seconds and then 800 sequential interrupt reads on each of two concurrent loopback clients.

| Runner | Previous interval Hz | New left Hz | New right Hz |
| --- | ---: | ---: | ---: |
| Windows | 65.4 | 400.0 | 400.0 |
| Linux | 400.2 | 400.0 | 400.1 |

RC18 serviced one pending interrupt per tick. Tokio 1.54.2 uses millisecond timeouts and skips ahead on late ticks with MissedTickBehavior::Skip. The older interval alone reproduced the observed ceiling on Windows. RC19 separates the high-resolution wait from asynchronous socket reads. The Windows run recorded zero missed slots. This is a short loopback measurement. Control exchanges and idle periods can cause gaps even with zero missed clock slots. Physical USB/IP host polling, Steam consumption, synchronization at startup and long-run reliability remain NOT_RUN for RC19. See the [diagnostic guide](trial.md#soak05).

## Published v0.1.0-rc.18

[RC18](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.18) was published from `ebddcb856d235f3817f1947354329c380ccbf44b`.
[All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49692481770). CI_VERIFIED workspace totals were
[220 on Windows](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49692481770/job/153069400114) and
[210 on Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49692481770/job/153069400610). The [artifact audit](validation/rc18-artifact-audit.json)
matched 195 source blobs, 69 ZIP members, the tag and four published digests.
Hardware wake after sleep, actual vibration, magnetic calibration and stick use remain NOT_RUN.

## Published v0.1.0-rc.17

[RC17](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.17) was published from `87394be76925ed652dda40f009215a8705a1b89e`.
[All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49623374294). CI_VERIFIED workspace totals were
[210 on Windows](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49623374294/job/152824440932) and
[200 on Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49623374294/job/152824440297). The [artifact audit](validation/rc17-artifact-audit.json)
matched 191 source blobs and 69 ZIP members and verified the tag and four
public digests against builds and regenerated checksums. Physical host wake,
0x05-only 400 Hz input, Steam operation, calibration and restoration remain
NOT_RUN. Follow the [trial guide](trial.md#soak05).

## Published v0.1.0-rc.16

[RC16](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.16) was published from `450438ff6947ce97b404d361797ed7b0d1a5eb25`.
[All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49617762771). CI_VERIFIED workspace totals were
[202 on Windows](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49617762771/job/152804323675) and
[192 on Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49617762771/job/152804324252). The [artifact audit](validation/rc16-artifact-audit.json)
matched 188 source blobs and 69 ZIP members and verified the tag and four
public digests against builds and regenerated checksums. Hardware wake,
storage readback, 400 Hz, simultaneous 05 and restoration remain NOT_RUN.
Follow the [trial guide](trial.md).

## Published v0.1.0-rc.15

[RC15](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.15) was published from `10a9b95643380e6950021df88757e41c1a82e615`.
[All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49610514961). CI_VERIFIED workspace totals were
[195 on Windows](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49610514961/job/152778217573) and
[186 on Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49610514961/job/152778216694). The [artifact audit](validation/rc15-artifact-audit.json)
matched 185 Git blobs in the source archive, checked 69 ZIP members and
verified the tag and four public digests against builds and regenerated checksums.
Physical button wake, advertisement classification, 05 notification routing
and restoration remain NOT_RUN. Follow the [trial guide](trial.md).

## Published v0.1.0-rc.14

[RC14](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.14) was published from `373043290da1ff6087e17c9a37a277f6e480bb44`.
[All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49599826897). CI_VERIFIED workspace totals were
[186 on Windows](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49599826897/job/152739745114) and
[177 on Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49599826897/job/152739744257). The recording regression
test selects the JSONL file even with Windows directory metadata present.
The [artifact audit](validation/rc14-artifact-audit.json) matched 179 Git
blobs in the source archive, checked 69 ZIP members and verified the tag
and four public digests against the builds and regenerated checksums.

RC13 passed both platform jobs but [publication](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49596963945/job/152736559328)
returned HTTP 403. RC14 includes those changes. Hardware acceptance remains
NOT_RUN for both revisions, including recovery, sustained 5 ms input, gyro
repeatability and concurrent common reports. See the [trial guide](trial.md).

## Published v0.1.0-rc.12

[RC12](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.12) was published from `69cb68dd38fa84e1f520af3c49cc68f805322888`. [All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49586242294).

| Gate | CI_VERIFIED evidence |
| --- | --- |
| [Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49586242294/job/152690881981) | 169 workspace tests, two extractor tests, 17 Node tests, CLI smoke and driver bundle check passed. AEL resolved all 130 verifier anchors. |
| [Windows](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49586242294/job/152690883108) | 178 workspace tests, two extractor tests, 17 Node tests, driver bundle check, simulated USB/IP host with native VIIPER and installer lifecycle passed. |
| [Source](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49586242294/job/152697771111) and [publication](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49586242294/job/152698794256) | The [artifact audit](validation/rc12-artifact-audit.json) matched 176 tracked files to Git, checked 69 runtime ZIP members and verified the tag and all four published hashes against the workflow archives and regenerated checksums. |

MOCK_VERIFIED locally with a separate test harness on the release processor. Over 3,600 seconds of simulated time, feed 63-byte frames every 5 ms including both endpoints. Omit left frames 72,000 through 72,499 after injecting a disconnect, then resume at 72,500. The processor accepted all 719,501 supplied left and 720,001 right reports. The 5 ms and 170–230 Hz criteria held in 3,597 left and 3,600 right one-second windows. Injecting 3,000 synthetic read results on the left and 180,001 common notifications on the right produced two candidate magnetic fits with no mode-change request. No valid physical gyro samples were provided. Both bias estimates remained empty.

HARDWARE_VERIFIED is still pending. See [the trial guide](trial.md) for real link, notification, calibration and restore checks.

## Published v0.1.0-rc.11

[RC11](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.11) was published on 2026-12-15 at 18:45 JST from `4a721eec5c1a89873ba9e030371ea0d4c663ca23`. [All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49509585359).

| Gate | CI_VERIFIED evidence |
| --- | --- |
| [Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49509585359/job/152420526329) | 164 workspace tests, two extractor tests, 17 Node tests, CLI smoke and driver bundle check passed. AEL resolved all 127 verifier anchors. |
| [Windows](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49509585359/job/152420526692) | 173 workspace tests, two extractor tests, 17 Node tests, driver bundle check, simulated USB/IP host with native VIIPER and installer lifecycle passed. |
| [Source](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49509585359/job/152424666795) and [publication](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49509585359/job/152425354645) | The [artifact audit](validation/rc11-artifact-audit.json) matched 171 tracked source files to Git, checked 69 runtime ZIP members and verified the tag and all four published hashes against downloaded workflow archives and the regenerated checksums. |

A local processor comparison (MOCK_VERIFIED) supplied 16,000 synthetic reports per side every 7.5 ms over 120 seconds of simulated time. Both automatic calibration options and magnetic input were enabled, with no common samples and no radio. RC10 suppressed the first 8,001 reports per side during the sweep. RC11 accepted all 16,000 per side and never requested a report mode change. This exercise isolates application behavior. It cannot measure BLE packet loss or radio reliability.

Hardware acceptance remains NOT_RUN. Verify sustained links on two UB500 adapters, compare measured input rates with magnetic input on and off, and check recovery, Steam Input and G600 coexistence.

## Published v0.1.0-rc.10

[RC10](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.10) was published on 2026-12-15 at 18:11 JST from `9bbc8e2150f27440a7595ec24f6f0c739a32b3b3`. [All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49503496403).

| Gate | CI_VERIFIED evidence |
| --- | --- |
| [Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49503496403/job/152399626480) | 161 workspace tests, two extractor tests, 17 Node tests, CLI smoke and driver bundle check passed. AEL resolved all 124 verifier anchors. |
| [Windows](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49503496403/job/152399626057) | 170 workspace tests, two extractor tests, 17 Node tests, driver bundle check and installer lifecycle passed. The separate native VIIPER test exercised both Joy-Con endpoints through a simulated USB/IP host. |
| [Source](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49503496403/job/152404197066) and [publication](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49503496403/job/152404853859) | The [artifact audit](validation/rc10-artifact-audit.json) matched 169 tracked source files to Git, checked 69 runtime ZIP members, and verified the tag and all four published hashes against downloaded workflow artifacts and the regenerated checksum file. |

Additional local simulation (MOCK_VERIFIED) used the Linux sidecar with a synthetic host for 120 seconds. The bridge accepted 30,765 state changes. Four seven-second pauses of the left reader yielded 11,501 left and 15,001 right reports. No old left press survived the pauses. A separate loopback check exercised descriptor requests, fragmented headers, queued reads and unlink. These checks exercised virtual output only.

Hardware acceptance remains NOT_RUN. Check sustained input and notification recovery with two radios, device enumeration on the owned Windows hub, Steam pairing, each motion preference and fallback, and G600 coexistence. Measure the actual axes, scale and timing.

## Published v0.1.0-rc.9

[Release 482884681](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.9) was published on 2026-12-15 at 17:26 JST from `f5f10b18057232ab7c55fc346b415ae043eb4cc8`. [All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49495937651).

| Gate | CI_VERIFIED evidence |
| --- | --- |
| [Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49495937651/job/152373841490) | 155 workspace tests, two extractor tests, 17 Node tests and the separate driver bundle check passed. The strict AEL check resolved all 120 verifier anchors. |
| [Windows](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49495937651/job/152373841152) | 164 workspace tests, two extractor tests and 17 Node tests passed. This includes the side report selectors, first-input gate, rejection handling and prior error clearing. Separate checks covered the packaged driver files, simulated VIIPER host and installer lifecycle without installing physical drivers. |
| [Source](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49495937651/job/152377826473) and [publication](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49495937651/job/152378303590) | The [artifact audit](validation/rc9-artifact-audit.json) verified the release commit, tag and four asset hashes against the downloaded workflow archives and regenerated checksum list. Checked 67 runtime entries and compared 163 tracked source files with Git. |

**NOT_RUN on hardware.** On two UB500s, check that Diagnostics shows increasing Reports on each side, that the player lights come on and that each side resumes input independently after link loss. The tests exercise synthetic responses and input. They do not establish real BLE timing, LED behavior, virtual device installation or Steam Input compatibility.

## Published v0.1.0-rc.8

[Release 482864560](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.8) was published on 2026-12-15 at 17:06 JST from `e674c4190b098167a2e1fd731f582652abd08006`. [All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49492778577).

| Gate | CI_VERIFIED evidence |
| --- | --- |
| [Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49492778577/job/152363281111) | 152 workspace tests, two extractor tests, 17 Node tests and the actual driver bundle check passed. The strict AEL check resolved 116 verifier anchors. |
| [Windows](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49492778577/job/152363281428) | 161 workspace tests, two extractor tests and 17 Node tests passed. The separate driver bundle and simulated USB/IP host checks passed, as did the installer lifecycle test with physical device setup skipped. |
| [Source](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49492778577/job/152367134856) and [publication](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49492778577/job/152367683888) | The [artifact audit](validation/rc8-artifact-audit.json) verified the release target, tag and four asset hashes against the downloaded workflow archives and regenerated checksum file. Checked 67 runtime members and compared all 161 tracked release source files with Git. |

The scripted HCI tests cover both packaged ROM variants, warm reopen and rejected revisions. Synthetic advertisements exercise side selection, ambiguity, cancellation and address type filtering. The runtime test follows one side through disconnection, rescan and resumed input while the other holds a button. The [native capture](design/verification.md#rc8-continuous-discovery) uses simulated devices.

**NOT_RUN on hardware.** Check initial discovery on two dedicated UB500s, link loss on each side while holding an input on the other, recovery with the GUI closed, and Stop while scanning. Physical firmware loading, BLE/GATT, driver installation, Steam Input and G600 coexistence remain unverified.

## Published v0.1.0-rc.7

[Release 482830760](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.7) was published on 2026-12-15 at 16:32 JST
from `b56b07e194f4b8bd51b123fdc16448b64d95b33f`. [All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49487523670).

| Gate | CI_VERIFIED evidence |
| --- | --- |
| [Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49487523670/job/152345796479) | 143 workspace tests, two extractor tests and 17 Node tests passed. The strict AEL check resolved 107 verifier anchors with zero errors or warnings. |
| [Windows](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49487523670/job/152345796800) | 152 workspace tests, two extractor tests and 17 Node tests passed. These include a disposable HKCU marker test, OEM receipt compatibility, OEM restoration with mocks, and pointer interaction with both controller menus. The separate VIIPER smoke used a simulated USB/IP host. Installer tests covered retention, reinstall, blocked removal and selective purge with /SKIPOUTPUT=1. |
| [Source](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49487523670/job/152349584296) and [publication](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49487523670/job/152350158581) | The [artifact audit](validation/rc7-artifact-audit.json) matched four public assets to workflow outputs and the regenerated checksum list. It checked 65 runtime members, compared 156 tracked source blobs with Git and confirmed the release tag. |

Both CI platforms separately passed the runtime verifier against the four
extracted driver files including the UDE INF DriverVer 12.1.30.403.
No driver was installed during those checks. The app and installer are unsigned.
Hardware acceptance remains NOT_RUN for real UDE registration, UAC, signed OEM
UB500 switching and restoration, two-radio discovery, Steam Input and G600 coexistence.

## Published v0.1.0-rc.6

[Release 482806324](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.6)
was published on 2026-12-15 at 16:07 JST from
`f85ff1948bb1665938400314e70de1e20bc68f8b`.
[All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49483231676).

| Gate | CI_VERIFIED evidence |
| --- | --- |
| [Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49483231676/job/152334388266) | 140 workspace tests, two extractor tests and 17 Node tests passed. The strict AEL check resolved 102 verifier anchors with no errors or warnings. |
| [Windows](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49483231676/job/152334388652) | 147 workspace tests, two extractor tests and 17 Node tests passed. The separate native VIIPER test used a simulated USB/IP host. The installer completed the install, retention, reinstall and purge tests with `/SKIPOUTPUT=1`. |
| [Source](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49483231676/job/152337154336) and [publication](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49483231676/job/152337785274) | The [independent audit](validation/rc6-artifact-audit.json) compared GitHub's four public asset sizes and digests against the downloaded workflow outputs and regenerated checksum list. It checked 63 runtime files, compared 152 source blobs to Git and confirmed the tag points to the tested commit. |

The application and installer are unsigned. Hardware acceptance remains NOT_RUN
for multiple physical UB500 radios with warnings, UAC, driver switching,
automatic VIIPER virtual device provisioning, recovery and G600 coexistence.

## Published v0.1.0-rc.5

[Release 482752268](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.5) was published 2026-12-15 15:06 JST
from `a3ee9110e961fb8db9ac0e216afc4fe5217d917a`. [All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49475193031).
The application and installer are unsigned.

| Gate | CI_VERIFIED evidence |
| --- | --- |
| [Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49475193031/job/152304950671) | 138 workspace tests, 2 extractor tests and 17 Node tests passed. Formatting, Clippy, mock CLI and driver extraction passed. Strict AEL checked 55 entities, 223/223 public source symbols and 98/98 verifier anchors with no errors or warnings. |
| [Windows Server 2022](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49475193031/job/152304950385) | 144 workspace tests, 2 extractor tests and 17 Node tests passed. Formatting, Clippy, native GUI build, PE imports and upstream catalog and filter signature checks passed. The packaged and installed CLI processed 60 reports, merged L/R and released the pad before desktop input. |
| Native VIIPER | The separately gated test ran successfully on Windows with the packaged executable. It opened three streams and a synthetic USB/IP host. The host checked Switch 2 Pro identity, button, stick and IMU bytes and neutral state. No Windows driver was loaded. |
| Installed Apps | A malformed test ledger blocked destructive cleanup with helper code 11. Retention and explicit purge both returned 0. The retained config hash matched and explicit purge preserved an unrelated file. |
| [Source](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49475193031/job/152308450669) and [publication](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49475193031/job/152308950896) | [Independent audit](validation/rc5-artifact-audit.json) matched the tag and commit, checked the four public asset digests and lengths against workflow artifacts and regenerated checksums, verified all 61 runtime members and compared all 147 tracked source blobs with Git. |

The integrator separately reran [both offline comparisons](research/accuracy.md)
against the release revision. The 71,317 endpoint matches and the 14 quiet
interval results reproduced. A synthetic v3 CLI replay checked the merged pad
with a recorded bias, signed optical movement, unchanged legacy bindings,
raw common XYZ and unchanged configuration files. [Native previews](design/verification.md)
used simulated input.

Hardware acceptance remains **NOT_RUN** for physical UB500 radios, actual
motion and magnetic accuracy, optical tracking, Steam recognition and motion
axes, G600 / G HUB coexistence, UAC and driver installation or recovery.

## Published v0.1.0-rc.4

[Release 482717239](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.4)
was published 2026-12-15 14:22 JST from `f2808ac341275a0a101c4867ad71d38ce6dfae7c`.
[All four jobs passed](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49469163370).
The application and installer are unsigned.

| Gate | CI_VERIFIED evidence |
| --- | --- |
| [Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49469163370/job/152284902317) | 118 workspace tests, 2 extractor tests, 17 Node tests, formatting, Clippy, mock CLI and extraction. Strict AEL passed with 53 entities, 208/208 symbols and 81/81 anchors resolved, zero warnings or errors. |
| [Windows Server 2022](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49469163370/job/152284902608) | 124 workspace tests, 2 extractor tests, 17 Node tests, formatting, Clippy, static CRT and PE checks, valid upstream catalog and filter signatures. Inno Setup 6.7.1 installed the runtime. Installed CLI processed 60 simulated reports and released all input. |
| Registered uninstall | Silent tests invoked the actual Installed Apps registration in an isolated account. Malformed ledger with purge requested returned helper code 11, leaving the app, ledger and settings available. After removing that synthetic fixture, default uninstall returned 0 and preserved the config hash. Reinstall followed by explicit purge returned 0, removed config and preserved an unrelated file. Windows Rust tests exercised recognized recordings, hardlinks, private access, unowned directories and ledger deletion. |
| [Source](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49469163370/job/152288295409) and [publication](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49469163370/job/152288825306) | [Independent audit](validation/rc4-artifact-audit.json) checked the public tag, all four sizes and hashes against workflow payloads and regenerated checksums, 46 runtime ZIP members and all 126 tracked Git blobs in the source archive. |
| Test correction | [Initial run](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49468340974) failed to reopen a hard-coded uninstaller path. The corrected test waits for descendant processes, verifies registration removal and resolves the registered path at each invocation. No failed candidate was published. |

Interactive Japanese and English dialogs, actual UAC, physical UB500 transitions,
WinUSB recovery across reboot, live virtual device removal and G600 / G HUB
coexistence remain **NOT_RUN**. CI installed no drivers.

## Published v0.1.0-rc.3

Published 2026-12-15 13:25 JST. [Release 482675613](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.3)
points at `0a864059fe779a0ba88385a81a9a1d9cb99d8fa5`.
[All four jobs succeeded](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49461518077).
The application and setup executable are unsigned. No driver was installed in CI.

| Gate | Execution evidence |
| --- | --- |
| [Linux](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49461518077/job/152260307249) | 107 workspace tests, 2 extractor tests, 17 Node tests, formatting, Clippy, CLI smoke, upstream extraction. AEL checked 52 entities, 207/207 symbols and 68/68 anchors with zero errors or warnings. |
| [Windows Server 2022](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49461518077/job/152260306793) | 112 workspace tests, 2 extractor tests, 17 Node tests, formatting, Clippy, static CRT build, PE dependency inspection, package inspection. Inbox model test checks available INF models and rejects absent ones. |
| Installation | The Inno installer installed into a fresh path with spaces. Every payload hash matched. The installed CLI processed 60 mock reports and neutralized, then the uninstaller removed the packaged files. Windows signature checks returned Valid for usbip2_ude.cat and usbip2_filter.sys with Microsoft Windows Hardware Compatibility Publisher. |
| [Source](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49461518077/job/152263441052) and [publication](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49461518077/job/152263945344) | The tag points at the tested source. The four published sizes and digests matched the two workflow archives' payloads and their combined checksums. Independent local checks verified 46 runtime ZIP entries and all 119 tracked source blobs. [Audit JSON](validation/rc3-artifact-audit.json). |
| Research | The local replay CLI recovered the Integrated 03 synthetic candidate [1370, −2541, 487]. Integrated 04 scaled axes were approximately [1368.54, −2538.56, 486.57]. Analysis on/off produced identical HID events. The original study corpus was not rerun. |
| Recovery | [Earlier Windows run](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49460943967) detected a test reading the private state ownership marker. The regression now selects the sole JSONL capture alongside unrelated files. The corrected workflow passed without changing state-directory security. |

[Native confirmation preview](validation/winusb.png) and [capture metadata](validation/winusb.json)
use simulated adapters. Real UAC interaction, cross-class USB driver changes,
non-elevated radio access, Bluetooth recovery, signed driver loading, radio
timing and physical G600 / G HUB coexistence remain **NOT_RUN**.

## Historical RC2 evidence

This record separates local execution, CI execution, and physical-device
acceptance. The immutable release source revision and actual CI links are
recorded below. An AEL verifier reference is not a test execution.

### RC2 research boundary

The Phase3 review distinguishes an envelope whose declared motion length is zero
from a four-byte motion header whose duration is zero. The former clears motion
history; the latter carries no sample while retaining history. The `rc.1` codec
retained history in both cases. That behavior is corrected in `rc.2`, with
separate regressions and decoder revision `phase3-2026-12-15-zero-length-reset`.
The new length-zero regression fails before the fix; the distinct duration-zero
case passes before and after it. This does not imply a new controlled
mid-session hardware observation.

The remaining Phase3 findings preserve the prior density correction and explicit
800 Hz assumption/controller-configuration provenance. Common report `0x05`,
acceleration-to-orientation timing and equivalent magnetic vectors are not promoted
to confirmed input/fusion behavior. The Rust comparison remains 347 context
frames; the separate research project's larger corpus is not claimed as a Rust
port execution. The reviewed report revision is frozen for this candidate.

Local `rc.2` integration passed 86 workspace Rust tests (app 21, process lifecycle
1, codec 17, core 12, output 15, transport 20), full-workspace Clippy with warnings
denied, and formatting. These commands used `--locked --offline` and
`--target-dir target/integration`. The reviewed AEL 0.2.0 candidate gate passed
with 50 entities, zero errors/warnings, 193/193 public symbols and 49/49 verifier
anchors. Release contract tests passed all 16 cases. The executed ordinary AEL,
fresh RC2 software CI, public asset hashes and publication are recorded below.
Historical RC1 results remain separately identified and are not tests of the
changed decoder.

## Published RC2 release

[Public prerelease v0.1.0-rc.2](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.2)
was observed published at **2026-12-15 04:51:44 JST**. GitHub release ID is
`482209348`; `draft:false`, `prerelease:true`, and the exact target is
`91165cc167bf3b8b840ad9cc14985d762f3be93f`. The Git tag points directly to that
same commit. [Workflow 49376372561](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49376372561)
completed successfully, including source job `151966325953` and publication job
`151967163820`. The workflow verified all uploaded hashes/sizes before publication
and rechecked the public receipt and actual tag afterward.

| Public asset | Bytes | SHA-256 |
| --- | ---: | --- |
| `joycon2-bridge-v0.1.0-rc.2-windows-x64.zip` | 10,323,943 | `73fdaffbe0346ac07d0c122aa52d6bc2ee40e7947ce99f7e6e91e07e27cfa96b` |
| `joycon2-bridge-v0.1.0-rc.2-corresponding-source.tar.gz` | 82,510,463 | `33422035a3493dbbe0c915720aec88c6829edb0840bb8494bf255659e79a6682` |
| `SHA256SUMS` | 230 | `b33b4dfdd35903b2c510aa3736a5d8269942eef2dd09dc379a4e0e285de89ff5` |

The independent [machine-readable artifact audit](https://github.com/GoryoDog/joycon2-bridge-rs/blob/main/docs/validation/rc2-artifact-audit.json)
also passed after downloading the actual CI artifacts. It checked the runtime's
43-member allowlist, CRCs, all manifest sizes/hashes, seven native images and
metadata, 20 committed text files and the real PE imports against CI dumpbin.
It checked all 104 source Git blobs, 485 locked Rust packages and 24,703 vendored
file hashes, 781 original upstream files, 1,129 Go vendor files and 818 license or
copying files. The source archive contains the exact Phase3 revision and 17 codec
tests. No new operator-document link failure was found.

The downloaded bytes were also checked with the committed draft/public receipt
CLI against the independently read live release and Git tag. Both passed. The
historical RC1 release remained a draft with its original source and assets.

These are the public RC2 bytes, distinct from the historical RC1 artifacts below.
The post-publication documentation commit records completed observations; it does
not change the release tag, application or corresponding-source archive.

## RC2 software validation

Verified source: `91165cc167bf3b8b840ad9cc14985d762f3be93f`.
[Workflow 49376372561](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49376372561)
executed the Phase3 boundary correction and the corrected release-by-ID tooling.

| Executed RC2 gate | Observed result |
| --- | --- |
| [Linux job 151962749897](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49376372561/job/151962749897) | PASS: 86 workspace Rust tests, 2 extractor tests, 16 Node contract tests, formatting, Clippy, executable mock smoke and unchanged driver-file extraction |
| [Windows job 151962748672](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49376372561/job/151962748672) | PASS: 90 workspace Rust tests, 2 extractor tests, 16 Node contract tests, formatting, Clippy, actual native GUI release build, executable smoke, signed-file trust and runtime packaging |
| AEL ordinary strict/depth check | PASS in this CI: 50 entities, zero errors/warnings, 193/193 public symbols covered, 49/49 verifier anchors resolved |
| Phase3 motion boundaries | Both L/R regressions passed: length zero clears only motion history; four-byte duration zero preserves history, clock and epoch |
| Windows state/lifecycle/TCP | All three real DACL tests, owned-child job termination, separate-process engine lifecycle and both fragmented-socket regressions passed |
| [Actual RC2 PE import inspection](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49376372561/artifacts/16802008335) | PASS: no external MSVC redistributable or debug CRT dependency in the optimized executable |
| Windows catalog/filter trust | Both unchanged upstream files report `Valid`, signed by `Microsoft Windows Hardware Compatibility Publisher` |

The release build used the explicit MSVC target and static CRT flags. The actual
executable smoke observed 30 reports per controller, key/button press and release,
neutral stop and `hardware_verified:false`. These jobs did not install a driver,
emit OS input or access physical controllers. Driver loading and G600 coexistence
remain unperformed hardware acceptance cases.

## Historical rc.1 software CI (unpublished)

Source: `74ae284dd75b461ee0e4982459c133623c8984a3`.
[Workflow 49369440874](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49369440874)
ran the corrected implementation. Both software-validation jobs completed
successfully; physical acceptance remains `NOT_RUN`.

| Executed gate | Result |
| --- | --- |
| [Linux job 151937963381](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49369440874/job/151937963381) | PASS: 85 workspace Rust tests, 2 extractor tests, 11 Node contract tests, format, Clippy, CLI smoke and four-file extraction |
| [Windows job 151937964094](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49369440874/job/151937964094) | PASS: 89 workspace Rust tests, 2 extractor tests, 11 Node contract tests, format, Clippy, optimized native GUI build and executable smoke |
| AEL 0.2.0 ordinary strict/depth gate | PASS: 48 entities, zero errors/warnings, 189/189 public symbols, 47/47 verifier anchors; no candidate-acceptance flag in CI |
| Windows state ownership and lifecycle | PASS: three DACL tests, separate-process engine/client persistence and owned-child job termination |
| TCP regressions | PASS: fragmented local control and delayed/fragmented HID streams on explicitly nonblocking accepted sockets |
| Actual release PE imports | PASS: `dumpbin /DEPENDENTS` inspected the built EXE; no external MSVC redistributable or debug CRT dependency |
| Upstream Windows signatures | PASS: `usbip2_ude.cat` and `usbip2_filter.sys` both `Valid`; signer `Microsoft Windows Hardware Compatibility Publisher` |

Windows used an explicit `x86_64-pc-windows-msvc` target with
`-C target-feature=+crt-static`. The PE inspection retains normal Windows system
DLL dependencies. The actual optimized executable's smoke run observed 30 reports
per controller, press/release, neutral stop, `held_keys:0` and
`hardware_verified:false`. Neither CI job installed a driver or emitted OS input.
Signature verification is not proof of successful kernel loading on owner hardware.
The project application EXE itself is not Authenticode-signed.

## Historical local integration evidence before rc.2

| Area | Executed evidence | Result |
| --- | --- | --- |
| Codec | 16 public/synthetic integration tests; independent corrected-reference comparison of 347 historical frames and 13,380 numeric values | PASS; maximum rate discrepancy 1.7763568394002505e-15 rad/s, within 1e-10 tolerance |
| Core | 12 tests including source ownership, duplicate/retired input, additive movement, mode transitions and collection expansion | PASS |
| Runtime and persistence | 8 unit tests including stale queued input, terminal sink errors, recording flush failure, failed persistence and finalization | PASS |
| Process lifecycle | Separate engine/client processes: continued acquisition after clients exit, mode update, stop, neutral output and saved configuration | PASS |
| Transport | 20 unit/mock/scripted-HCI tests, Linux lint and Windows MSVC compile | PASS; hardware NOT_RUN |
| Output | 15 tests: ABI vectors, loopback and timeout contracts, owned-device provisioning plans and unchanged bundle hashes | PASS |
| Distribution | Node package contract tests, Rust extractor tests and actual four-file extraction from the pinned upstream installer | PASS; no installer was executed |
| CLI smoke | Real built executable: init-config, doctor, 30 reports per side, key/button release and final neutral state | PASS; no OS input emitted |

The initial Linux workspace execution passed 83 tests: app 20, process lifecycle
1, codec 16, core 12, output 14, transport 20. Two additional meaningful TCP
regressions were added after the first Windows CI execution; their targeted
local checks passed, and the full final Linux workspace suite passed all 85 tests (app 21,
process lifecycle 1, codec 16, core 12, output 15, transport 20). Full-workspace Clippy with
`-D warnings` and formatting also pass. Windows MSVC compilation of the full
GUI and helper path passed locally; execution of Windows-only tests is a CI
gate. Native GUI review includes seven actual egui/Glow PNGs across setup,
connected, mode, pressed, slider, compact (900 x 660), and 150% scale
(1680 x 1170 physical pixels). The mode capture revealed a synthetic-pointer
scroll artifact; a failing-before regression and corrected capture verified
the fix. See [the native design record](design/native-ui.md).

AEL 0.2.0 final strict gate passed: 48 entities, zero errors/warnings,
189/189 public symbols covered, 47/47 verifier anchors resolved. The reviewed
lock is committed with the implementation. Windows execution and publication
evidence are recorded below when observed; pending work is not labelled passed.

## Physical acceptance

All hardware cases in [the acceptance register](ael/acceptance.md) remain
**NOT_RUN** in the build environment. In particular, none of the following is
established by a mock or successful Windows build:

- simultaneous physical Joy-Con 2 L/R with two actual UB500 revisions;
- WinUSB binding and normal firmware initialization on the owner's Windows PC;
- actual signed-driver loading and scoped-filter behavior with Secure Boot/HVCI;
- actual VIIPER keyboard/mouse delivery and latency under radio loss;
- G600 / G HUB coexistence or the cause of the earlier incident;
- the correctness of every unconfirmed sensor field or firmware variant.

The first public package is a prerelease with these limitations in its manifest,
notes and download title. Synthetic GUI review images are labelled as mock
display state and do not represent a physical-device session.


## First committed CI and Windows correction

[Run 49365908008](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49365908008)
checked source `04963e620b5e11b2ec65a788105fbfaa6961e4c9`.

- Linux completed successfully, including AEL, formatting, lint, tests, CLI smoke
  and verification of the four unchanged extracted driver files.
- Windows formatting and lint passed. All three private-directory ACL tests,
  the separate-process engine lifecycle test and the owned-child Windows job
  test also passed. The virtual HID TCP lifecycle test then failed with socket
  error 10053. The workflow correctly stopped before release packaging.
- The cause was the local mock server's accepted socket inheriting the Windows
  listener's nonblocking mode while its handler used blocking reads. Explicit
  accepted-socket mode and bounded read/write deadlines fix that mismatch.
- The production local-control handler used the same pattern, so it received
  the corresponding correction. Delayed/fragmented-input regressions reproduce
  both failures with explicitly nonblocking accepted sockets on Linux too;
  both fail before their fixes and pass afterward. Original HID delivery,
  accumulated movement, owned detach and error assertions remain in place.

These are software transport findings, unrelated to a diagnosis of the earlier
G600 incident. The corrected release revision passed Windows CI as recorded above before publication.

## Historical rc.1 artifact integrity (unpublished)

The actual artifacts from workflow 49369440874 were downloaded and inspected
independently after the two software jobs and source job succeeded.

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `joycon2-bridge-v0.1.0-rc.1-windows-x64.zip` | 10,314,144 | `97d49fa5190c5f403d66fe496f6d503d7241c45701b3e957889172b36084bbbe` |
| `joycon2-bridge-v0.1.0-rc.1-corresponding-source.tar.gz` | 82,492,192 | `70c9caf95f0b5124e8f2b69b29752dfc10719be39d870697a3f63ed1205ff5a7` |
| `SHA256SUMS` | 230 | `3b7b7ae6d35d94261b8c01211ef25a74884b51db75a4a0df4bcfac523d33a159` |

The runtime ZIP passed CRC and its exact 43-member allowlist. Every manifest size
and hash matched, including the native application, VIIPER and all four driver
files. Its 23 distinct application DLL imports matched the raw CI dumpbin output.
Seven PNGs matched their Git blobs; metadata parsed identically, with Windows
checkout CRLF conversions only. All runtime/setup document links resolve. Three
relative links in the verbatim upstream notice intentionally refer to its original
source tree, as explained in that file's header.

The corresponding-source archive passed gzip CRC, path/duplicate/link checks,
all 103 project Git blobs, all 485 Rust packages from both locks and 24,703
vendored file hashes, all 781 original upstream files, and the 1,129-file Go
vendor tree with original go.mod/go.sum. It retains 818 license/copying files.
Its BUILDING instructions include the explicit MSVC target and static CRT flags.

Publication job 151944073351 stopped before publication because the GitHub
release-by-tag endpoint returned HTTP 404 for its newly created draft. The
original byte-receipt verifier had not run at that point. Reading that draft by
release ID 482172198 succeeded, and the unchanged verifier subsequently passed
against its exact target and all three uploaded asset sizes and SHA-256 values.
The draft was not published. A subsequent Phase3 compatibility review identified
a motion-boundary contract change, so the project prepares a fresh `rc.2` build
and source archive. The old draft assets are not overwritten or promoted. The
release-ID correction is retained for the new candidate's publication workflow.

## Corresponding-source preflight

The exact first committed revision above produced an 82,499,169-byte archive
with SHA-256 `7c2dae8b6a61bf8b400006e4e4f888c37fa08269d3fbb61eea976d24a5ad8ebc`.
Independent archive verification checked gzip CRC, all 103 project Git blobs,
all 781 original upstream files, 485 Rust packages against both Cargo locks,
Go vendoring with unchanged go.mod/go.sum, and 818 license/copying files. No
archive path escape or link was present. This is preflight evidence for that
revision; the public release generates a new archive for its exact release SHA.
