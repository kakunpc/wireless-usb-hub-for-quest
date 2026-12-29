# Quest Proで旧型VIVE Facial Trackerを使う

[iza-42版](https://github.com/iza-42/wireless-usb-hub-for-quest) v0.2.0（2951456）から派生した、旧型 **0bb4:0321** 1台専用のAndroid USB/IPサーバーです。Quest ProのUSB-Cに接続したトラッカーをWi-Fi経由でWindowsに転送します。root、VirtualHere、独自ドライバー、署名検証の無効化は不要です。

目とまばたきはVirtual Desktop、口と舌はSRanipal経由でVRCFTに渡す構成を想定しています。このアプリが扱うのはUSB転送だけです。Quest Pro、usbip-win2 0.9.8.1、SRanipal、VRCFTの組み合わせと60fpsの維持は実機未検証です。

## 共有範囲と制約

- 起動時・USB挿入時には共有しません。対象機器を挿し、許可する**Windows PCのIPv4**を入力して「設定を保存して共有開始」を押します。設定はアプリ内に保存されます。変更時は先に共有を止めてください。CAMERAとhorizonos.permission.USB_CAMERA、対象USB機器のアクセスを許可します。録音権限は使いません。
- [標準USB/IP](https://docs.kernel.org/usb/usbip_protocol.html)にはこの構成で暗号化も暗号学的な認証もありません。映像や制御データは平文で流れます。許可PCは機器を直接操作できます。IPv4の一致だけでは端末の本人性を確認できず、DHCP再割り当て、同一NAT配下、通信の盗聴・改ざんに注意が必要です。VID/PIDも機器の真正性を証明しません。
- 全IPv4インターフェースでTCP 3240を待ち受けます。TCP接続の成立自体は防げません。accept直後に送信元を照合し、不一致ならUSB/IP要求を読む前に閉じます。信頼できる隔離LANでPCのIPを予約し、ルーターのポート転送や公衆Wi-Fiは使わないでください。未設定、ホスト名、IPv6、先頭ゼロ付き表記、ループバック等では起動しません。
- 共有中は画面を離れてもフォアグラウンドサービスが動きます。機器一覧の取得だけなら待機を継続します。インポート後の切断、USB取り外し、共有停止で終了します。再接続時は再度開始してください。PCの突然の電源断は検出まで時間がかかります。初期通信は5秒、インポート後は120秒の受信待ちタイムアウトがあります。待機を終えるときも「共有停止」を押してください。
- **ファームウェア更新は必ずPCへのUSB直結で行ってください。** ベンダー制御要求は転送されます。更新コマンドを識別して遮断する機能はありません。更新モード等の別IDは共有対象外です。

## APKの生成

JDK 17とAndroid SDKを用意し、ANDROID_HOMEを設定します。SDKのライセンスを確認して以下を実行します。Gradle 8.7、AGP 8.5.2、arm64-v8a、minSdk 29、targetSdk 32です。アプリに外部ライブラリは追加していません。

```powershell
& "$env:ANDROID_HOME\cmdline-tools\latest\bin\sdkmanager.bat" "platforms;android-34" "build-tools;34.0.0" "ndk;26.3.11579264" "platform-tools"
Get-FileHash .\gradle\wrapper\gradle-wrapper.jar -Algorithm SHA256
# 下記のJARハッシュと一致することを確認
.\gradlew.bat --no-daemon assembleDebug
& "$env:ANDROID_HOME\platform-tools\adb.exe" install -r .\app\build\outputs\apk\debug\app-debug.apk
```

[Gradle公式チェックサム](https://gradle.org/release-checksums/)の8.7 Wrapper JARは `cb0da6751c2b753a16ac168bb354870ebb1e162e9083f116729cec9c781156b8` です。配布ZIPのSHA-256はgradle-wrapper.propertiesに固定しています。Linuxでは `./gradlew --no-daemon assembleDebug` を使用します。Actionsの成功した実行からもArtifactsの `quest-usbip-apk` を取得できます。いずれもデバッグ署名です。署名鍵が異なるAPKは上書きできません。継続利用時は同じローカル鍵でビルドしてください。

## 実機確認の順序

1. **PC直結**　旧型トラッカーをWindowsに直接接続し、デバイスマネージャーのハードウェアIDとSRanipalで口・舌が反応することを確認します。必要な更新はここで済ませ、機器を外します。
2. **Quest Pro**　開発者モードでAPKを導入し、QuestのWi-FiのIPv4とPCの `ipconfig` で使用中のLANのIPv4を別々に控えます。Questにトラッカーを接続し、アプリでPCを指定して開始します。許可PCとUSBパス、接続待ちの表示を確認します。対象外USB機器では許可ダイアログも共有も発生しないことを確認します。
3. **Windows**　[usbip-win2](https://github.com/vadimgrn/usbip-win2/releases) 0.9.8.1を通常の署名検証を有効にしたまま導入します。以下のIPはQuest側の例です。busidは一覧の0bb4:0321の行に合わせます。別PCからは一覧が取得できないこと、許可PCではデバイスマネージャーに対象が現れ、QuestがPC接続中になることを確認します。

   ```powershell
   usbip list -r 192.168.1.30
   usbip attach -r 192.168.1.30 -b 1-2
   usbip port
   ```

4. **VRCFT**　Virtual Desktopで目のトラッキングを有効にし、VRCFTでVirtual Desktop EyeとSRanipal Expressionを併用します。目・まばたきと口・舌を別々に動かして入力を確認します。同じ部位への二重入力を避けます。
5. **連続稼働**　PC有線LAN、Quest専用に近いWi-Fi環境でVirtual Desktopと併用し、30分以上、映像の欠落、表情の停止、再接続、発熱、電池消費を記録します。400×400 YUY2 60fpsの映像だけで毎秒19.2 MB（153.6 Mbps）です。USB/IPやVR映像の分も余裕が必要です。実際の解像度とフレームレートはPCのUVCキャプチャ統計等で確認してください。カメラを占有する場合はSRanipalと別に測定します。
6. **終了と復帰**　`usbip port` で番号を確認し `usbip detach -p <番号>` を実行します。停止表示とTCP 3240の閉鎖を確認します。再度開始してlistからやり直し、USB抜去・Wi-Fi切断・共有停止でも復帰を確認します。再挿入後はbusidが変わる場合があります。

## 自動検証と設計上の上限

LinuxでJDK 17、Clang、compiler-rt、Linux USBヘッダーを用意し、ルートで `bash tests/run.sh` を実行します。JavaのIP・機器判定、実際のTCPソケットを使った拒否・一覧・インポート・切断・再起動、模擬ioctlによるISO異常値、分割送信失敗、unlinkを検査します。CはASan/UBSanを有効にします。実際のUSBカーネルドライバー、Androidの権限画面やスループットはテスト対象外です。

同時に処理する接続は1件、インポート後は単調時計の1秒区間あたり最大16,384コマンド、1転送4 MiB、保留128要求・合計32 MiBまでです。ISOは最大1024パケットを128個ずつ分割し、重複しない範囲を検証してからusbfsに渡します。IN応答では各パケットの実データを詰め、元のoffsetを返します。不正要求や上限超過時は接続を終了します。
