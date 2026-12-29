# Quest Proで旧型VIVE Facial Trackerを使う

[iza-42版](https://github.com/iza-42/wireless-usb-hub-for-quest) v0.2.0（2951456）から派生した、旧型 **0bb4:0321** 1台専用のAndroid USB/IPサーバーです。Quest ProのUSB-Cに接続したトラッカーをWi-Fi経由でWindowsに転送します。root、VirtualHere、独自ドライバー、署名検証の無効化は不要です。

目とまばたきはVirtual Desktop、口と舌はSRanipal経由でVRCFTに渡す構成を想定しています。このアプリが扱うのはUSB転送だけです。Quest Pro、usbip-win2 0.9.8.1、SRanipal、VRCFTの組み合わせと60fpsの維持は実機未検証です。

## まず使うには

[GitHub Actions](https://github.com/kakunpc/wireless-usb-hub-for-quest/actions) で同じ成功runのArtifactsから **quest-desktop-windows-x64** と **quest-usbip-apk** をダウンロードして展開します。Windows側で使うのは `quest-desktop.exe` だけです。通常の接続操作にターミナル、別起動の中継、Apple Bonjourは必要ありません。旧CLI版は互換用に残しています。

### 初回

1. Windows x64 PCとQuest Proを信頼できる同じプライベートLANにつなぎます。PCのネットワークがパブリックの場合、Windows側は自動発見・広告を開始しません。アプリはネットワーク設定やファイアウォール規則を変更しません。
2. Windowsで通常権限でEXEを開きます。「検証済み」の場合は導入済みなので次へ進みます。「未導入」のときだけ「初回セットアップ」を押します。**復元ポイントを先に作成することを推奨します。すべてのUSB 3.0ハブが再起動するため、転送・録音・通話などを終了してください。** 警告を確認し、UACと公式インストーラーの画面に従います。既定の導入先とClientを維持し、完了後は手動でWindowsを再起動してEXEを開き直します。再起動を自動実行しません。
3. QuestにAPKを一度導入して開き、トラッカーをUSB-Cに接続します。既存のデバッグ版とは署名鍵が異なる場合があります。アプリはUSBを挿しただけでは起動しません。
4. Questの「LAN上のPCを選択」でWindows画面と一致するIPv4を選びます。複数NICがある場合はQuestへの経路で使うIPv4を選びます。最初は非圧縮を推奨します。「設定を保存して共有開始」→「確認して共有」を押し、必要な権限を許可します。共有中は別の機器や別のPCへ切り替えません。
5. Windowsの「LAN上のQuest」から該当する**共有中**のIPv4を選び、方式とIPを確認して「接続」を押します。接続確認で同意すると、GUIがUSB/IP一覧から対象のbusidを選び、公式クライアントで接続します。機器一覧に対象外機器や複数機器がある場合は接続しません。
6. 接続したポート、受信帯域、転送量の比を確認します。非圧縮時はドライバーが直接通信するため受信量は**NIC全体**で、Virtual Desktop等も含みます。圧縮時は中継で実測したQuest→PCの受信量です。転送量 / 元データはヘッダー込みの累計で、小さいほど節約できています。

### 2回目以降と終了

- 両アプリを開き、Questで保存済みPCのIPv4を確認して共有を開始し、Windowsで対象と方式を選んで「接続」します。保存済みのIPや広告を根拠にした自動共有・自動接続はありません。
- 見つからない場合は、Quest側にPCのIPv4を入力し、Windows側には共有開始後にQuestに表示されるIPv4を入力します。両方で同じ方式を選択します。マルチキャスト遮断、ゲストWi-Fiの端末分離、VPN、複数NICに注意してください。手動指定でも端末間のTCP疎通は必要です。
- 「切断」またはWindowsの閉じるボタンで自分の接続を終了します。USB/IPポートが消え、Questが停止表示になることを確認します。接続前の待機も終える場合はQuestで「共有停止」を押してください。広告も止めるには両アプリを閉じます。USB抜去やWi-Fi変更後は再度共有を開始します。
- 公式CLIが応答しない、ポートを特定できない、識別情報が変わった場合は、他機器を切断しないため番号だけでdetachしません。Quest側で共有を停止してください。外部ツールによる同時操作やプロセス強制終了は避けてください。通常終了時に再照合しますが、公式CLIの照合と切断は別操作です。
- 導入キャンセル・失敗時は「再確認」を押します。別版、別フォルダー、署名不一致、ドライバー残存などの状態では上書きや削除をしません。既存環境を維持し、導入元・版・再起動の要否を確認してください。アップデート機能はありません。

### ドライバーと配布元

[公式usbip-win2 v.0.9.8.1](https://github.com/vadimgrn/usbip-win2/releases/tag/v.0.9.8.1) の **USBip-0.9.8.1-x64.exe**（26,083,632バイト）を未改変で内包します。配布GUI自体は未署名です。内包するインストーラーのAuthenticode署名とドライバーカタログの署名は別々に検査します。署名検証やセキュアブートを無効化しないでください。

| 検査対象 | 固定値・確認事項 |
| --- | --- |
| インストーラー SHA-256 | `38cad6d4432b52d5bb9409d9ad03b72fdffc4ada4cd3a48fbeca1a2752a8518a` |
| 発行者 | Cloudyne Systems (Scheibling Consulting AB) ／ 証明書の拇印 `9AC56B6C76141395D74FFF6652818376E80B9C95` |
| usbip2_filter.cat、usbip2_ude.cat | Microsoft Windows Hardware Compatibility Publisher。各SHA-256とINF・SYS名は[ビルド時検査](scripts/verify_package.py)を参照 |
| 導入済みの判定 | 公式のアンインストール情報、既定のProgram Files配下、両ドライバーの登録、[usbip.exeとlibusbip.dllの公式パッケージ内ハッシュ](relay/desktop/driver.ps1)、CLIの署名を確認 |

[公式セットアップのソース](https://github.com/vadimgrn/usbip-win2/blob/v.0.9.8.1/userspace/innosetup/setup.iss)には以前のインストールを自動削除する処理があります。GUIは既存環境を検出したらセットアップを開始しません。未導入時のみ明示同意の後、専用一時フォルダーに新規展開してファイルをロックし、署名・ハッシュと未導入状態を再確認してから公式セットアップだけに昇格を要求します。[Inno Setupオプション](https://jrsoftware.org/ishelp/topic_setupcmdline.htm)は `/TYPE=compact /NORESTART /RESTARTEXITCODE=3010 /NOCLOSEAPPLICATIONS` です。USBハブの再起動や、公式セットアップによるVC++ランタイム導入は別途発生し得ます。

[usbip-win2のBSD 2-Clause全文](relay/desktop/USBIP-LICENSE.txt)と圧縮ライブラリ、Rustの依存ライセンスはGUIの「ライセンス」から確認できます。署名されたパッケージ内の各ソフトウェアにはそれぞれの提供条件が適用されます。

### 発見の仕組み

Questは[Android NsdManager](https://developer.android.com/develop/connectivity/wifi/use-nsd)、Windowsは[mdns-sd](https://docs.rs/mdns-sd/0.23.1/mdns_sd/)を使用します。Windows GUIはOS標準のWin32コントロールをRustから呼び、ブラウザーや別のGUIランタイムを同梱しません。通常権限での確認にはWindows PowerShellを非表示で使い、ユーザーのプロファイルは読み込みません。

DNS-SDの `_qusb-pc._tcp.local.` と `_qusb-hmd._tcp.local.` をmDNS（UDP 5353）で探索します。IPv4はAレコード、方式と状態はTXT（v=1、modes=012、state、Questのmode）を使います。PCのSRV 3240は互換方式の識別用で、PCのLAN側でUSB/IPを待ち受けません。広告にUSBの内容や利用者名は含めません。ランタイムで付けたインスタンス名とIPv4を使い、同名機器や複数のアドレスを区別します。名前・IP・可用状態は偽装やキャッシュの影響を受けます。**発見は認証ではありません。** RFC1918アドレスでも公衆Wi-Fiの場合があります。信頼できるLANでのみ開いてください。

Windowsではプライベートまたはドメイン認証済みのNICを定期的に調べ、QuestはWi-Fiの変更を監視します。GUIの圧縮接続はEXE内部の中継を介し、接続ごとに127.0.0.1の空きポートを1つ使います。GUIとCLIを同時に操作しないでください。

## 転送方式

| Questの選択 | Questの待受 | 既存CLIでusbipに渡す宛先 |
| --- | --- | --- |
| 非圧縮（初期値） | TCP 3240 | QuestのIPv4 |
| LZ4（低遅延） | TCP 3241 | 中継の127.0.0.1 |
| Zstandard（高速設定） | TCP 3241 | 中継の127.0.0.1 |

選択は開始時に保存されます。切り替えるときは一度停止します。圧縮はUSB/IPのバイト列を可逆変換します。画質設定やフレームレートは変更しませんが、処理負荷、無線の混雑、パケットロスで遅延や欠落が生じる可能性があります。実機で比較して選んでください。

## 共有範囲と制約

- 起動時・USB挿入時には共有しません。対象機器を挿し、許可する**Windows PCのIPv4**を入力して「設定を保存して共有開始」を押します。設定はアプリ内に保存されます。変更時は先に共有を止めてください。CAMERAとhorizonos.permission.USB_CAMERA、対象USB機器のアクセスを許可します。録音権限は使いません。
- [標準USB/IP](https://docs.kernel.org/usb/usbip_protocol.html)にはこの構成で暗号化も暗号学的な認証もありません。映像や制御データは平文で流れます。許可PCは機器を直接操作できます。IPv4の一致だけでは端末の本人性を確認できず、DHCP再割り当て、同一NAT配下、通信の盗聴・改ざんに注意が必要です。VID/PIDも機器の真正性を証明しません。
- QuestのWi-FiのプライベートIPv4で選択した方のTCPポートだけを待ち受けます。TCP接続の成立自体は防げません。accept直後に送信元を照合し、不一致ならUSB/IP要求を読む前に閉じます。信頼できる隔離LANでPCのIPを予約し、ルーターのポート転送や公衆Wi-Fiは使わないでください。未設定、ホスト名、IPv6、先頭ゼロ付き表記、ループバック等では起動しません。
- 共有中は画面を離れてもフォアグラウンドサービスが動きます。機器一覧の取得だけなら待機を継続します。インポート後の切断、USB取り外し、共有停止で終了します。再接続時は再度開始してください。PCの突然の電源断は検出まで時間がかかります。初期通信は5秒、インポート後は120秒の受信待ちタイムアウトがあります。待機を終えるときも「共有停止」を押してください。
- **ファームウェア更新は必ずPCへのUSB直結で行ってください。** ベンダー制御要求は転送されます。更新コマンドを識別して遮断する機能はありません。更新モード等の別IDは共有対象外です。

- トンネルも平文です。XXH32は偶発的な破損の検出用で認証機能はありません。信頼できるPC上でのみ中継を使ってください。PCの他のローカルプロセスもloopbackに接続できます。機器情報と映像はUSB/IP接続相手以外に送らず、ファイル保存しません。中継が表示するのは宛先、方式、統計とエラーです。

## ソースからAPKとWindows版を生成

JDK 17とAndroid SDKを用意し、ANDROID_HOMEを設定します。SDKのライセンスを確認して以下を実行します。Gradle 8.7、AGP 8.5.2、arm64-v8a、minSdk 29、targetSdk 32です。PowerShell 7とtarで、リポジトリのルートから先に依存ソースを展開します。中継をビルドする場合はRust stable（x86_64-pc-windows-msvc）とVisual StudioのC++ビルドツール、Windows SDKが必要です。

```powershell
pwsh -File ./scripts/codecs.ps1
# GUI版ではPython 3とWindows標準の署名検証も使用
pwsh -File ./scripts/usbip.ps1
pwsh -File ./scripts/notices.ps1
cargo build --locked --release --manifest-path relay/Cargo.toml --features desktop --bins
# GUIの出力は relay/target/release/quest-desktop.exe
# 中継の出力は relay/target/release/quest-relay.exe
& "$env:ANDROID_HOME\cmdline-tools\latest\bin\sdkmanager.bat" "platforms;android-34" "build-tools;34.0.0" "ndk;26.3.11579264" "platform-tools"
Get-FileHash .\gradle\wrapper\gradle-wrapper.jar -Algorithm SHA256
# 下記のJARハッシュと一致することを確認
.\gradlew.bat --no-daemon assembleDebug
& "$env:ANDROID_HOME\platform-tools\adb.exe" install -r .\app\build\outputs\apk\debug\app-debug.apk
```

[Gradle公式チェックサム](https://gradle.org/release-checksums/)の8.7 Wrapper JARは `cb0da6751c2b753a16ac168bb354870ebb1e162e9083f116729cec9c781156b8` です。配布ZIPのSHA-256はgradle-wrapper.propertiesに固定しています。Linuxでも先に `pwsh -File ./scripts/codecs.ps1` を実行し、`./gradlew --no-daemon assembleDebug` を使用します。Actionsの成功した実行からもArtifactsの `quest-usbip-apk`、`quest-desktop-windows-x64` と `quest-relay-windows-x64` を取得できます。APKはデバッグ署名です。中継は署名なしのユーザー空間CLIです。署名鍵が異なるAPKは上書きできません。継続利用時は同じローカル鍵でビルドしてください。

### 依存ソース

[scripts/codecs.ps1](scripts/codecs.ps1) が公式ソースのSHA-256を検証してからvendorに展開します。APKと中継は同じソースをコンパイルします。外部の圧縮DLLは不要です。クリーンな作業ツリーでビルドし、vendorの内容は編集しないでください。

- [LZ4 1.12.0](https://github.com/lz4/lz4/releases/tag/v1.12.0) lib/lz4.c はBSD-2-Clause。
- [Zstandard 1.6.0](https://github.com/meta/zstd/releases/tag/v1.6.0) の圧縮・展開と同梱xxHashはBSDライセンスを選択。配布時は[ライセンス原文](app/src/main/assets/THIRD_PARTY.txt)を同梱します。
- Rustのビルド時だけ使うcc、find-msvc-tools、shlexはMITまたはApache-2.0。バージョンとチェックサムは[Cargo.lock](relay/Cargo.lock)を参照してください。

## 実機確認の順序（GUIと従来CLIの比較）

1. **PC直結**　旧型トラッカーをWindowsに直接接続し、デバイスマネージャーのハードウェアIDとSRanipalで口・舌が反応することを確認します。必要な更新はここで済ませ、機器を外します。
2. **Quest Pro**　開発者モードでAPKを導入し、QuestのWi-FiのIPv4とPCの `ipconfig` で使用中のLANのIPv4を別々に控えます。Questにトラッカーを接続し、アプリでPCを指定して開始します。許可PCとUSBパス、接続待ちの表示を確認します。対象外USB機器では許可ダイアログも共有も発生しないことを確認します。
3. **Windows**　上記GUIだけで3方式を順番に試し、デバイスマネージャーで機器を確認します。比較のため既存CLIを使う場合だけ、GUIから切断して閉じ、次の操作を行います。まずQuestで非圧縮を選んでください。以下のIPはQuest側の例です。busidは一覧の0bb4:0321の行に合わせます。別PCからは一覧が取得できないこと、許可PCではデバイスマネージャーに対象が現れ、QuestがPC接続中になることを確認します。

   ```powershell
   usbip list -r 192.168.1.30
   usbip attach -r 192.168.1.30 -b 1-2
   usbip port
   ```

   **圧縮接続**　直結モードの確認後はdetachし、QuestでLZ4かZstandardを選択してもう一度開始します。許可PCには引き続きPCのLAN側IPv4を指定します。Windows中継の配布フォルダーで次を実行します。Zstandardの場合だけ末尾の `lz4` を `zstd` に変えます。

   ```powershell
   .\quest-relay.exe 192.168.1.30 lz4
   ```

   中継を開いたまま別のPowerShellで次を実行します。busidはlistに表示された番号に読み替えてください。

   ```powershell
   usbip list -r 127.0.0.1
   usbip attach -r 127.0.0.1 -b 1-2
   usbip port
   ```

   方式の不一致や破損時は切断し、非圧縮には切り替えません。中継が起動できなければローカルの3240を他のプロセスが使用していないか確認します。中継は一覧取得後も待機します。終了はdetach後に中継の画面でCtrl+Cです。

4. **VRCFT**　Virtual Desktopで目のトラッキングを有効にし、VRCFTでVirtual Desktop EyeとSRanipal Expressionを併用します。目・まばたきと口・舌を別々に動かして入力を確認します。同じ部位への二重入力を避けます。
5. **連続稼働**　PC有線LAN、Quest専用に近いWi-Fi環境でVirtual Desktopと併用し、30分以上、映像の欠落、表情の停止、再接続、発熱、電池消費を記録します。400×400 YUY2 60fpsの映像だけで毎秒19.2 MB（153.6 Mbps）です。USB/IPやVR映像の分も余裕が必要です。実際の解像度とフレームレートはPCのUVCキャプチャ統計等で確認してください。カメラを占有する場合はSRanipalと別に測定します。
6. **終了と復帰**　GUI版は「切断」を押します。CLI版は`usbip port` で番号を確認し `usbip detach -p <番号>` を実行します。停止表示とQuestの待受ポートの閉鎖を確認します。再度開始してlistからやり直し、USB抜去・Wi-Fi切断・共有停止でも復帰を確認します。再挿入後はbusidが変わる場合があります。

### 実機測定

同じPC、アクセスポイント、Virtual Desktopのビットレート、トラッカーの設定と動作で3方式を比較します。最初にPC直結で基準を取り、各方式でウォームアップ後に同じ時間だけ計測します。無線側の実効帯域はルーターの端末別統計等で確認してください。映像やUSBパケットの保存は不要です。目・口・舌の追従、フレーム欠落、Virtual Desktopのネットワーク遅延、Questの温度・消費電力、PCのCPUとメモリも記録します。

中継は方向別にデータ処理時（約2秒間隔）と終了時にセッション累計を表示します。rawは元のUSB/IPバイト数、wireはトンネルヘッダー込みのバイト数、ratioはwire/raw、Mbpsは開始からの平均wire帯域です。local_codecはPC側の圧縮または展開と検査の累計経過時間です。Questの処理時間や往復遅延は含みません。

## 自動検証と設計上の上限

Windowsでは上記ソース準備後に `pwsh -File ./tests/driver.ps1` と `cargo test --locked --release --manifest-path relay/Cargo.toml --features desktop` を実行します。セットアップはモックのみです。GUIテストはウィンドウを非表示で作成し、デバイスやドライバーを使わずに操作の有効・無効を確認します。CIでは整形とClippyも実行します。実際のUACとインストール、LAN上の相互探索、QuestとWindowsのUSB接続およびVRでの精度・遅延は別途手動で検証してください。

Linuxで上記ソースを展開し、JDK 17、Clang、compiler-rt、Linux USBヘッダー、RustとCargoを用意してルートで `bash tests/run.sh` を実行します。JavaのIP・機器判定、実際のTCPソケットを使った拒否・一覧・インポート・切断・再起動、模擬ioctlによるISO異常値、分割送信失敗、unlinkを検査します。CはASan/UBSanを有効にします。実際のUSBカーネルドライバー、Androidの権限画面やスループットはテスト対象外です。

同時に処理する接続は1件、インポート後は単調時計の1秒区間あたり最大16,384コマンド、1転送4 MiB、保留128要求・合計32 MiBまでです。ISOは最大1024パケットを128個ずつ分割し、重複しない範囲を検証してからusbfsに渡します。IN応答では各パケットの実データを詰め、元のoffsetを返します。不正要求や上限超過時は接続を終了します。

Cargoがある場合、Rust中継とCの模擬サーバーをloopbackで接続し、非圧縮・LZ4・Zstdの一覧、import、IN/OUT、unlinkの応答をバイト単位で比較します。Windowsの `cargo test --locked --release --manifest-path relay/Cargo.toml` はLinux専用の模擬サーバーを除く境界値・破損・RAW・TCP分割結合と途中切断を検証します。

## 圧縮トンネル v1

USB/IPを双方向のバイトストリームとして扱います。TCPの読み取り境界とUSB転送境界は独立です。各方向で順序を保ち、レコードが揃い次第転送します。後続データを待ってまとめる処理や無制限のキューはありません。

| オフセット | バイト数 | 内容（整数はビッグエンディアン） |
| --- | ---: | --- |
| 0 | 4 | ASCII QUSB |
| 4 | 4 | バージョン1、方式（1=LZ4、2=Zstd）、RAWフラグ（0/1）、予約0 |
| 8 | 4 | 復元長と格納長、各2バイト |
| 12 | 4 | 方向別の連番。接続ごとに0から始め32ビットで巡回 |
| 16 | 4 | 復元データのXXH32（seed 0） |
| 20 | 4 | 格納データのXXH32（先頭20バイトのXXH32をseedとする） |
| 24 | 可変 | RAW、LZ4ブロックまたはZstd単一フレーム（レベル−1） |

格納長と復元長は1〜16,384バイト、展開比は最大1,024倍です。辞書は使いません。Zstdのウィンドウも16 KiBまでです。64バイト未満、圧縮で縮まらない場合や展開比上限を超える場合はRAWです。方式はRAWでも検査します。トンネルの各受信側は1秒区間あたり65,536レコード・復元後256 MiBまでに制限します。1セッション、各方向に固定長の平文・通信バッファと圧縮器の作業領域を確保します。Questの転送ループは処理中のI/Oを5秒で打ち切ります。中継は部分読み書きのタイムアウトを1秒、処理期限を5秒として各I/Oの前後で確認します。アイドル時の中継の読み取り上限は125秒です。

## 合成ベンチマーク

Linuxで依存ソースの展開後に `bash tests/bench.sh` を実行します。以下はWindows上のDocker、Ubuntu 24.04、x86_64、Clang 18.1.3、-O3での1回の測定です。**Quest Proや実際のカメラの測定値ではありません。**

400×400 YUY2の合成12フレームを繰り返し、各条件で600フレーム（192,000,000バイト）を処理して全バイトを照合しました。階調は輝度に2ビットの疑似ノイズを加えたパターンです。乱数は全バイトを疑似乱数化した比較用入力です。帯域は60fps換算で、トンネルヘッダーを含みUSB/IP・TCP/IP・無線ヘッダーは除きます。

| 入力 | 方式 | 格納バイト | Mbps | 圧縮 µs/フレーム | 展開 µs/フレーム | CPU 1コア換算 | 最大RSS KiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 階調 | 非圧縮 | 192000000 | 153.600 | 3.68/5.78/35.32 | 2.73/2.76/17.98 | 0.053% | 4992 |
| 階調 | LZ4 | 136531300 | 109.225 | 661.96/765.98/1596.88 | 134.67/166.08/239.20 | 4.796% | 5184 |
| 階調 | Zstd | 110577700 | 88.462 | 856.08/1081.38/10465.32 | 262.33/362.41/4589.40 | 6.726% | 5568 |
| 乱数 | 非圧縮 | 192000000 | 153.600 | 4.13/9.57/17.96 | 2.67/2.85/14.16 | 0.057% | 4992 |
| 乱数 | LZ4 | 192288000 | 153.830 | 65.20/86.08/295.43 | 47.85/66.48/229.71 | 0.694% | 5184 |
| 乱数 | Zstd | 192288000 | 153.830 | 73.18/95.14/263.93 | 47.33/63.15/243.10 | 0.738% | 5568 |

各時間は平均/p95/最大です。非圧縮欄はメモリコピーの参考値です。CPUは圧縮・展開・照合を同じプロセスで行ったCPU時間を10秒分の映像で割った値です。RSSは入力生成領域を含む各プロセスのピークです。実際のパケット分割、通信待ち、無線負荷、Questの温度によって結果は変わります。特にランダム入力ではRAWに付くヘッダー分だけ帯域が増えました。
