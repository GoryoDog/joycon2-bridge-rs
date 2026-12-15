# Joy-Con 2 Bridge v0.1.0-rc.12

Windows 11 x64 プレリリース。UB500 2 台と Joy-Con 2 左右を使った 60 分の統合試験を追加しました。

**Stop → アプリを終了 → setup.exe で上書き → Diagnostics → Start 200 Hz trial** の順に進めてください。両側の通常入力を維持しながら、切断・再接続、0x05 の並列取得、校正候補を一度で記録します。15 分で静置、16 分で全方向にゆっくり回転、17〜20 分で再び静置してください。

試験時のみ v26 を UB500 の RAM に一時ロードします。通常の Start は従来どおりです。異常終了や復元未確認時はエンジンを止めて UB500 を抜き差ししてください。ログは %LOCALAPPDATA%\GoryoDog\JoyCon2Bridge\data\trial-*.jsonl に残ります。

アプリとインストーラーは未署名です。SHA256SUMS をご確認ください。RC12 の 200 Hz 維持、左の切断改善、Steam Input と G600 の共存は実機未確認です。

[統合試験と判定方法](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.12/docs/trial.md) · [変更内容](https://github.com/GoryoDog/joycon2-bridge-rs/compare/v0.1.0-rc.11...v0.1.0-rc.12)
