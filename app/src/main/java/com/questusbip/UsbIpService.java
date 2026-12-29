package com.questusbip;

import android.app.*;
import android.content.*;
import android.hardware.usb.*;
import android.net.wifi.WifiManager;
import android.net.ConnectivityManager;
import android.net.Network;
import android.os.*;
import java.util.concurrent.*;

public class UsbIpService extends Service {
    static volatile String status = "停止中";
    static volatile boolean running;
    static int activeMode, connectionState;
    // Serialize native ownership across service recreation. Never join USB threads on the UI thread.
    private static final ExecutorService worker = Executors.newSingleThreadExecutor();
    private final Handler main = new Handler(Looper.getMainLooper());
    private UsbManager usb;
    private String pc, path;
    private volatile Pairing tls;
    static boolean legacy;
    private int method;
    private Network link;
    private String local;

    @Override public void onCreate() {
        super.onCreate();
        Lan.get(this).start();
    }
    private PowerManager.WakeLock cpu;
    private WifiManager.WifiLock wifi;
    private PendingIntent request;
    private boolean registered, recover;
    private int generation;
    private volatile boolean closed;

    private final BroadcastReceiver result = new BroadcastReceiver() {
        public void onReceive(Context context, Intent intent) {
            if (closed || request == null) return;
            request.cancel();
            request = null;
            open();
        }
    };

    private static boolean tracker(UsbDevice device) {
        return device != null && Policy.tracker(device.getVendorId(), device.getProductId());
    }

    @Override public int onStartCommand(Intent intent, int flags, int id) {
        if (pc != null) return START_NOT_STICKY;
        pc = intent == null ? null : intent.getStringExtra("pc");
        NotificationManager nm = getSystemService(NotificationManager.class);
        nm.createNotificationChannel(new NotificationChannel("usbip", "USB/IP", NotificationManager.IMPORTANCE_LOW));
        startForeground(1, new Notification.Builder(this, "usbip")
                .setSmallIcon(android.R.drawable.stat_sys_upload)
                .setContentTitle("VIVE Facial Tracker · " + (Policy.id(pc) ? pc.substring(0,8) : pc))
                .setContentText("タップして共有を停止する画面を開く")
                .setContentIntent(PendingIntent.getActivity(this, 0, new Intent(this, MainActivity.class),
                        PendingIntent.FLAG_IMMUTABLE)).build());
        running = true;
        legacy = intent != null && intent.getBooleanExtra("legacy",false);
        if (legacy ? !Policy.privateIp(pc) : (!Policy.id(pc) || !Pairing.store(this).contains(pc)))
            return finish("登録PCを選択してください");
        method = intent.getIntExtra("method", 0);
        if (method < 0 || method >= Policy.MODES.length) return finish("転送方式エラー");
        recover=!legacy && intent.getBooleanExtra("recover",false);
        return attempt();
    }

    private int attempt(){
        if(closed)return START_NOT_STICKY;
        if(!legacy && !Pairing.store(this).contains(pc))return finish("登録が削除されました");
        activeMode = method;
        link = Lan.wifi(this);
        local = Lan.wifiAddress(this, link);
        if (local == null) return retry("プライベートIPv4のWi-Fiに接続してください");
        if (!legacy) tls = new Pairing(this, local, pc);
        usb = getSystemService(UsbManager.class);
        try {
            for (UsbDevice d : usb.getDeviceList().values()) {
                if (!tracker(d)) continue;
                path = d.getDeviceName();
                if (usb.hasPermission(d)) open();
                else {
                    status = "USB許可待ち";
                    String action = getPackageName() + ".USB_PERMISSION";
                    IntentFilter filter = new IntentFilter(action);
                    if (Build.VERSION.SDK_INT >= 33) registerReceiver(result, filter, RECEIVER_NOT_EXPORTED);
                    else registerReceiver(result, filter);
                    registered = true;
                    request = PendingIntent.getBroadcast(this, 0, new Intent(action).setPackage(getPackageName()),
                            PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_CANCEL_CURRENT);
                    usb.requestPermission(d, request);
                    main.postDelayed(() -> { if (request != null) finish("USB許可タイムアウト"); }, 60000);
                }
                return START_NOT_STICKY;
            }
        } catch (SecurityException e) { return finish("USB権限エラー"); }
        return retry("トラッカー未接続");
    }

    private void open() {
        status = "接続準備中";
        final int turn=++generation;
        Pairing channel=tls;
        worker.execute(() -> {
            if (closed) return;
            boolean ok = false;
            try {
                UsbDevice d = usb.getDeviceList().get(path);
                if (tracker(d) && usb.hasPermission(d)) {
                    UsbDeviceConnection connection = usb.openDevice(d);
                    if (connection != null) {
                        try {
                            ok = Native.start(connection.getFileDescriptor(), connection.getRawDescriptors(), path, pc, method, local, !legacy);
                        } finally { connection.close(); } // native owns a duplicate
                    }
                }
            } catch (RuntimeException ignored) { }
            if (ok && channel != null) {
                try {
                    channel.listen(method,null,() -> main.post(() -> {if(turn==generation)ready(true);}));
                    main.post(()->{if(!closed && turn==generation)retry("通信終了");});
                } catch (Exception e) {
                    main.post(() -> { if (!closed && turn==generation) retry("TLS起動・接続失敗。Wi-Fiと鍵を確認してください"); });
                }
                return;
            }
            boolean started = ok;
            main.post(() -> {if(turn==generation)ready(started);});
        });
    }

    private void ready(boolean started) {
                if (closed) return;
                if (!started) {
                    UsbDevice d=usb.getDeviceList().get(path);
                    if(Policy.retry(recover,closed,tracker(d),tracker(d) && usb.hasPermission(d))) {retry("USB接続待ち");return;}
                    finish("USB許可・接続または待受ポートを確認してください"); return; }
                try {
                    cpu = getSystemService(PowerManager.class).newWakeLock(
                            PowerManager.PARTIAL_WAKE_LOCK, "questusbip:server");
                    cpu.acquire();
                    wifi = getApplicationContext().getSystemService(WifiManager.class)
                            .createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "questusbip:wifi");
                    wifi.acquire();
                    monitor();
                } catch (SecurityException e) { finish("ロック取得失敗"); }
    }

    private void monitor() {
        if (closed) return;
        if (!link.equals(Lan.wifi(this))
                || !local.equals(Lan.wifiAddress(this, link))) {
            retry("Wi-Fiが変更されました。許可PCを再確認してください");
            return;
        }
        int state = Native.state();
        connectionState = state;
        if (state == 0 || !tracker(usb.getDeviceList().get(path))) { retry("切断"); return; }
        status = (state == 2 ? "PC接続中" : "接続待ち") + " · " + (legacy ? "平文 " + pc : "TLS · " + Pairing.store(this).getString(pc,"") + " " + tls.failure) + " · " + Policy.MODES[method] + "\nQuest " + local + "\nVIVE Facial Tracker " + path;
        main.postDelayed(this::monitor, 500);
    }

    private int finish(String reason) {
        status = "停止中 · " + reason;
        stopSelf();
        return START_NOT_STICKY;
    }

    @Override public void onDestroy() {
        closed = true;
        releaseAttempt();
        running = false;
        Lan.get(this).stop();
        super.onDestroy();
    }

    private int retry(String reason){
        if(closed)return START_NOT_STICKY;
        if(!recover)return finish(reason);
        releaseAttempt();
        status=reason+" · 自動待機中（5秒後に再試行）";
        main.postDelayed(this::attempt,5000);
        return START_NOT_STICKY;
    }

    private void releaseAttempt(){
        generation++;
        main.removeCallbacksAndMessages(null);
        if (registered) unregisterReceiver(result);
        if (request != null) request.cancel();
        if (tls != null) tls.close();
        worker.execute(Native::stop);
        if (cpu != null && cpu.isHeld()) cpu.release();
        if (wifi != null && wifi.isHeld()) wifi.release();
        if (!status.startsWith("停止中")) status = "停止中";
        connectionState = 0;
        registered=false;
        request=null;
        tls=null;
        cpu=null;
        wifi=null;
    }

    @Override public IBinder onBind(Intent intent) { return null; }
}
