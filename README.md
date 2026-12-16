# Joy-Con 2 Bridge

Joy-Con 2 の左右を Steam Input 向けの初代 Joy-Con 互換の仮想デバイス 2 台として出力し、光学マウスやキーボードにも切り替えられる、Windows 向けのネイティブ Rust アプリケーションです。初期構成は **Joy-Con 2 L/R と UB500 2 台**。GUI を閉じても、別プロセスの入力エンジンが処理を続けます。Python、WebView、ブラウザーは実行に不要です。仮想 HID 出力には同梱するネイティブ VIIPER と、変更していない署名済み usbip-win2 ドライバを使用します。

**このプレリリースは `0.1.0-rc.18` です。** ソフトウェアの試験結果と実機の検証結果を分けて記録します。この開発環境では UB500 2 台・Joy-Con 2 L/R・G600 を使った Windows 実機試験を実施していません。実機受入項目は `NOT_RUN` のままです。VR、SteamVR、OSC、仮想 HMD は今回の対象に含みません。

- [Windows x64 インストーラー](https://github.com/GoryoDog/joycon2-bridge-rs/releases/download/v0.1.0-rc.18/joycon2-bridge-v0.1.0-rc.18-windows-x64-setup.exe)
- [Windows x64 ZIP をダウンロード](https://github.com/GoryoDog/joycon2-bridge-rs/releases/download/v0.1.0-rc.18/joycon2-bridge-v0.1.0-rc.18-windows-x64.zip)
- [リリースノート・対応ソース・SHA256SUMS](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.18)

RC18 では通常ボタン復帰の登録処理を更新し、Steam からの簡易振動と光学マウスのスティック操作を追加しました。[更新と試験の手順](release/notes-v0.1.0-rc.18.md)を確認してください。 **Diagnostics → Start 400 Hz · 05** で[0x05 単独の統合試験](docs/trial.md#soak05)を行えます。最初の120秒に復帰後の校正候補取得と操作確認をまとめ、残りは通常使用でレートと切断を測ります。通常の Start には適用されません。

RC16 では **Diagnostics → Test 400 Hz + 05** で通常ボタン復帰・登録先・400 Hz の実測・0x05 を一度に確認できます。最初は再登録せず、SYNC は画面で求められた側だけ長押しします。400 Hz は試験専用で実機未確認です。

**Diagnostics → Run short 05 test** の最初に[ボタン復帰診断](docs/trial.md#ボタン復帰診断)を行います。左右の合図に合わせて通常ボタンを押してください。復帰のみなら **Test button wake** を選べます。

RC14 では Stop 後に **Diagnostics → Record controller input locally** で次の起動・試験の入力記録を予約できます。[保存先と注意点](docs/trial.md)

RC13 では、停止中に **Controllers → Connection setup · WinUSB → Set up button wake** を選ぶと左右別に復帰先を登録できます。Switch 2 の登録が置き換わる場合があります。[設定手順と注意点](docs/setup.md#button-wake)

**Diagnostics → Record 90 s motion test** で [左右の地磁気・ジャイロ比較](docs/trial.md#90秒のモーション試験) を開始できます。操作は 25〜55 秒の全方向回転と前後の静置です。

停止中に **Diagnostics → Run short 05 test** を押すと、左右の 0x05 と通常通知の購読順を 1 回の操作で比較できます。[短時間試験](docs/trial.md#0x05-短時間試験)

停止中の **Diagnostics → Start 200 Hz trial** から [60 分の統合試験](docs/trial.md) を開始できます。試験時に限り、専用 UB500 2 台の RAM に v26 を一時ロードします。
- [CI の実行結果](https://github.com/GoryoDog/joycon2-bridge-rs/actions)
- [セットアップと運用](docs/setup.md)
- [アーキテクチャ](docs/architecture.md) / [AEL の正本](.ael/system.k)
- [検証結果と残る実機確認](docs/validation.md)

![Native GUI with explicitly simulated controller state](docs/design/ub500/scanning-normal.png)

スキャン待機画面（シミュレーション）です。接続後に片方が切れると、その側だけ自動で再スキャンします。RC11 以降は自動地磁気校正中も通常入力を維持します。`Diagnostics` に左右別の実測受信頻度（Input rate）と Bluetooth 接続間隔（BLE interval）を表示します。

RC4 以降は Windows から削除するときに、管理対象の UB500 を元の Bluetooth ドライバーに戻し、仮想デバイスを削除できます。設定と記録は既定で保持します。**RC3 以前に切り替えたアダプタは先に手動で復元してください。** [削除手順と対象範囲](docs/setup.md#8-アンインストール)

## 初期版の機能

| 項目 | 内容 |
| --- | --- |
| 接続 | アダプタを個別に選択し、各アダプタへ 1 台の Joy-Con 2 を割り当てる。再接続も各系統で独立。 |
| 出力 | 既定は Joy-Con pair。結合時のジャイロは右優先・左優先・左右独立から選択。Output で右だけ光学マウス、または名前付きキー・マウス設定へ切り替えられる。 |
| 操作モード | 両手、左手のみ、一時停止。左手のみのモードで通常の右手マウスと併用できる。 |
| キー入力 | 左スティックの WASD、ボタンから HID キーへの割り当て編集。 |
| マウス入力 | 右スティック、ボタン、任意で光学相対移動・ジャイロ移動。感度を変更できる。 |
| センサー | バージョン付きのデコーダ、設定値の出所表示、3 秒の静止校正、任意の接続時補正、実験的な地磁気校正。 |
| 終了・切断 | その入力源が保持しているキーとボタンを解放。古い入力や相対移動を再生しない。 |
| 診断 | 接続状態、設定確認、ローカルでの生レポート記録とオフライン再生。 |
| モック | 実機・ドライバ・OS 入力を使わずに、同じ解析・割り当て経路を試験する。 |
| GUI | Rust / egui の明るいリキッドデザイン。動きを減らす・透明度を減らす設定を用意。 |

[出力仕様](docs/research/pad.md) · [校正手順](docs/research/calibration.md) · [従来方式との比較](docs/research/accuracy.md) · [GUI 画面](docs/design/verification.md)

Steam のコントローラ設定で左右の Joy-Con を結合します。Steam での実機認識・軸・倍率は未検証です。光学・ジャイロのマウス入力は初期値では無効です。解析が確定していないフィールドを磁気方位や温度として扱わず、未確認の値は出所とともに保持します。

## まず画面とモックを試す

インストール後にスタートメニューから開くか、ZIP を展開して `joycon2-bridge.exe` を開きます。フォルダー構成は保持してください。`Controllers` → `Connection setup · WinUSB` を開き、下へスクロールして `Virtual gamepad, keyboard & mouse` の `Setup options` にある `Use simulated controllers` を有効にし、`Start preview` を押します。GUI のモック起動では OS に入力を送りません。実機へ切り替えるときは `Stop` を押し、`Use simulated controllers` を無効にしてから接続設定を進めます。

コマンドで確認する場合は PowerShell から次を実行できます。

```powershell
.\joycon2-bridge.exe demo --json
.\joycon2-bridge.exe doctor --json
```

`demo` は左右各 30 レポートを解析し、ゲームパッドとキー・マウスの押下と解放をメモリ上で確認します。`doctor` は現在の構成を読み取ります。どちらもドライバをインストールしません。

## 実機セットアップの前提

専用の UB500（2357:0604）を左右別々に選び、`Set up WinUSB` で表示されたポートと ID を確認してください。`Use WinUSB` を押すと管理者権限で対象の 1 台だけを BTHUSB から WinUSB に切り替えます。通常の Bluetooth 接続が切れるため、入力手段を別に確保してください。OEM 版の BTHUSB は、署名と機種を確認できる元のドライバーを記録してから切り替えます。戻す場合は `Restore Bluetooth` を使います。

RTL8761BU ファームウェアを同梱しています。左右の `Scan & auto-connect` をオンにし、各 Joy-Con 2 の SYNC ボタンをランプが流れるまで長押しします。左右と仮想出力の設定がそろうと自動で保存し、接続を開始します。RC5 以前と ZIP 版では `Set up output devices` も実行します。インストーラーとアプリ本体は未署名です。

統合研究 03 の P0 モデルは、[解析手順](docs/research/codec.md) に従って `replay --analyze-p0` で確認できます。

RC6 以降のインストーラーは VIIPER の仮想出力を自動設定します。UB500 の選択は不要です。複数台接続時は `Connection setup · WinUSB` で警告コードとポートを確認できます。アプリが所有権を記録した仮想コントローラー／ハブだけにフィルタを設定します。共有ドライバの不一致、既存の広域フィルタ、所有権が不明なデバイスがある場合は理由を表示して停止します。元の usbip インストーラーを実行する代替経路はありません。

G600 / G HUB の過去の不具合原因は未特定です。今回の変更はフィルタの適用範囲を限定する実装であり、その不具合が実機で解消したという判定ではありません。詳しい手順、終了方法、再起動が必要な場合の扱いは [セットアップ](docs/setup.md) を参照してください。

## 開発

Rust のバージョンは `rust-toolchain.toml`、依存関係は `Cargo.lock`、設計ツールは `package-lock.json` で固定します。Node / AEL / Go / アーカイブ抽出ツールは開発・配布用で、利用者の実行環境には不要です。

```sh
cargo test --workspace --all-targets --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo fmt --all -- --check
npm ci
AEL_BIN="$PWD/node_modules/.bin/ael" bash scripts/check-ael.sh
cargo run -p jc2-app -- demo --json
```

Linux で GUI をビルドする場合のシステム依存は CI の `Native GUI build prerequisites` に記載しています。Windows 配布物は Windows CI の MSVC ツールチェーンでビルドします。開発・変更の手順は [AGENTS.md](AGENTS.md)、設計変更の手順は [AEL 運用規約](docs/ael/README.md) を正本とします。

## ライセンスと出所

本体は GPL-3.0-only です。変更した上流コード、VIIPER、usbip-win2、通常ファームウェアの形式、設計スキルの出所を [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) に記載しています。配布時は Windows バイナリと対応ソースアーカイブを同じリリースに掲載します。私有の解析ログ、実デバイスのアドレス、ペアリング情報は公開物に含めません。
