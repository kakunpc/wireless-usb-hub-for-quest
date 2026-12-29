package com.questusbip;

import android.content.Context;
import android.content.SharedPreferences;
import android.os.ParcelFileDescriptor;
import android.security.keystore.*;
import android.system.Os;
import android.system.OsConstants;
import java.io.*;
import java.net.*;
import java.nio.charset.StandardCharsets;
import java.security.*;
import java.security.cert.CertificateException;
import java.security.cert.X509Certificate;
import java.security.spec.ECGenParameterSpec;
import java.util.*;
import java.util.concurrent.*;
import javax.net.ssl.*;

final class Pairing implements Closeable {
    private static final String OLD_ALIAS = "qusb-tls-v2";
    private static final String ALIAS = "qusb-tls-v3";
    private static final ScheduledThreadPoolExecutor deadlines = new ScheduledThreadPoolExecutor(1);
    static { deadlines.setRemoveOnCancelPolicy(true); }
    private static KeyStore.PrivateKeyEntry entry;
    private final SharedPreferences pins;
    private final Context context;
    private final String expected, address;
    private volatile boolean closed;
    private volatile ServerSocket listener;
    private volatile Socket active;
    private volatile FileDescriptor bridge;
    volatile String failure = "", registered = "";

    interface Confirm { boolean compare(String code) throws InterruptedException; }

    Pairing(Context app, String local, String target) {
        context = app.getApplicationContext();
        pins = store(app);
        address = local;
        expected = target;
    }

    static SharedPreferences store(Context app) {
        return app.getSharedPreferences("trusted-pcs", Context.MODE_PRIVATE);
    }

    private static synchronized String identity() throws GeneralSecurityException, IOException {
        if (entry == null) throw new KeyStoreException("Identity not initialized");
        return fingerprint((X509Certificate)entry.getCertificate());
    }

    static synchronized String initialize(Context context) throws GeneralSecurityException, IOException {
        if (entry == null) {
            KeyStore ks = KeyStore.getInstance("AndroidKeyStore");
            ks.load(null);
            // Existing pins belong to the old identity. Never rotate it under them.
            String alias = !ks.containsAlias(ALIAS) && !store(context).getAll().isEmpty()
                    ? OLD_ALIAS : ALIAS;
            if (!ks.containsAlias(alias)) {
                if (alias.equals(OLD_ALIAS)) throw new KeyStoreException("Missing registered identity");
                KeyPairGenerator generator = KeyPairGenerator.getInstance("EC", "AndroidKeyStore");
                generator.initialize(new KeyGenParameterSpec.Builder(ALIAS,
                        KeyProperties.PURPOSE_SIGN | KeyProperties.PURPOSE_VERIFY)
                        .setAlgorithmParameterSpec(new ECGenParameterSpec("secp256r1"))
                        // TLS may pass a precomputed SHA-256 digest to the Keystore signer.
                        .setDigests(KeyProperties.DIGEST_SHA256, KeyProperties.DIGEST_NONE).build());
                generator.generateKeyPair();
            }
            entry = (KeyStore.PrivateKeyEntry)ks.getEntry(alias, null);
        }
        return fingerprint((X509Certificate)entry.getCertificate());
    }

    private static String fingerprint(X509Certificate cert) throws CertificateException {
        try {
            byte[] bytes = MessageDigest.getInstance("SHA-256").digest(cert.getEncoded());
            StringBuilder result = new StringBuilder();
            for (byte b : bytes) result.append(String.format(Locale.ROOT,"%02x", b & 255));
            return result.toString();
        } catch (NoSuchAlgorithmException ex) { throw new CertificateException(ex); }
    }

    private SSLSocket secure(Socket raw, boolean enroll) throws Exception {
        identity();
        X509ExtendedKeyManager manager = new X509ExtendedKeyManager() {
            public String chooseServerAlias(String type, Principal[] issuers, Socket socket) {
                return type.startsWith("EC") ? ALIAS : null;
            }
            public String chooseEngineServerAlias(String type, Principal[] issuers, SSLEngine engine) {
                return chooseServerAlias(type, issuers, null);
            }
            public String[] getServerAliases(String type, Principal[] issuers) { return new String[]{ALIAS}; }
            public PrivateKey getPrivateKey(String alias) { return entry.getPrivateKey(); }
            public X509Certificate[] getCertificateChain(String alias) {
                return new X509Certificate[]{(X509Certificate)entry.getCertificate()};
            }
            public String[] getClientAliases(String type, Principal[] issuers) { return null; }
            public String chooseClientAlias(String[] types, Principal[] issuers, Socket socket) { return null; }
        };
        X509TrustManager trust = new X509TrustManager() {
            public void checkClientTrusted(X509Certificate[] chain, String auth) throws CertificateException {
                if (chain == null || chain.length != 1) throw new CertificateException();
                String actual = fingerprint(chain[0]);
                if (!Policy.acceptKey(enroll, expected, actual, pins.contains(actual))) {
                    if(enroll) failure=pins.contains(actual) ? "Q3 このPCはQuestに登録済みです。片側のみなら登録を削除して再試行" : "Q3 選択したPCと鍵が異なります。PC名とIDを確認してください";
                    throw new CertificateException();
                }
            }
            public void checkServerTrusted(X509Certificate[] chain, String auth) throws CertificateException {
                throw new CertificateException();
            }
            public X509Certificate[] getAcceptedIssuers() { return new X509Certificate[0]; }
        };
        // A fresh context prevents a previous session ticket from bypassing a revoked pin.
        SSLContext tls = SSLContext.getInstance("TLSv1.3");
        tls.init(new KeyManager[]{manager}, new TrustManager[]{trust}, null);
        SSLSocket socket = (SSLSocket)tls.getSocketFactory().createSocket(raw,
                raw.getInetAddress().getHostAddress(), raw.getPort(), true);
        socket.setUseClientMode(false);
        socket.setNeedClientAuth(true);
        socket.setEnabledProtocols(new String[]{"TLSv1.3"});
        socket.setSoTimeout(5000);
        socket.startHandshake();
        return socket;
    }

    void listen(int method, Confirm confirm, Runnable ready) throws Exception {
        initialize(context);
        boolean enroll = confirm != null;
        if (closed || (!enroll && !pins.contains(expected))) throw new IOException();
        try (ServerSocket ss = new ServerSocket()) {
            listener = ss;
            ss.setReuseAddress(true);
            ss.bind(new InetSocketAddress(InetAddress.getByName(address), 3242), 2);
            if (closed) return;
            ready.run();
            while (!closed && (enroll || Native.state() == 1)) {
                try (Socket raw = ss.accept()) {
                    active = raw;
                    if (closed) return;
                    if (!Policy.privateIp(raw.getInetAddress().getHostAddress())) continue;
                    raw.setTcpNoDelay(true);
                    ScheduledFuture<?> timeout = deadlines.schedule(() -> quiet(raw), 6, TimeUnit.SECONDS);
                    if (enroll) failure="Q2 TLS 1.3接続に失敗";
                    try (SSLSocket socket = secure(raw, enroll)) {
                        if (enroll) failure="Q4 PCの登録要求を受信できません";
                        DataInputStream in = new DataInputStream(socket.getInputStream());
                        OutputStream out = socket.getOutputStream();
                        if (in.readInt() != (0x51540200 | (enroll ? 4 : method))) {
                            if (enroll) { failure="登録手順が異なります。同じ配布回のEXEとAPKを使用してください"; return; }
                            continue;
                        }
                        String actual = fingerprint((X509Certificate)socket.getSession().getPeerCertificates()[0]);
                        if (!Policy.acceptKey(enroll, expected, actual, pins.contains(actual))) continue;
                        timeout.cancel(false);
                        failure = "";
                        out.write(1);
                        out.flush();
                        if (enroll) {
                            socket.setSoTimeout(75000);
                            String code = "PC  " + actual.substring(0,16) + "\nQuest  " + identity().substring(0,16);
                            failure="Quest側で拒否または照合時間切れ";
                            if (!confirm.compare(code) || closed) return;
                            failure="PC承認待ちで切断。PC側の表示を確認してください";
                            if (in.readUnsignedByte() != 1) return;
                            failure="PC表示名の受信失敗";
                            int n = in.readUnsignedByte();
                            if (n < 1 || n > 24) return;
                            byte[] data = new byte[n];
                            in.readFully(data);
                            String name = new String(data, StandardCharsets.US_ASCII);
                            if (closed || !Policy.label(name)) return;
                            if (pins.getAll().size() >= 32) {failure="登録上限32台です";return;}
                            byte[] own = Policy.questName(identity()).getBytes(StandardCharsets.US_ASCII);
                            failure="PCの登録保存確認を受信できませんでした";
                            socket.setSoTimeout(10000);
                            out.write(1); out.write(own.length); out.write(own); out.flush();
                            if (in.readUnsignedByte()!=2 || closed) return;
                            failure="Questでの登録保存に失敗しました";
                            if (!pins.edit().putString(actual, name).commit()) {
                                pins.edit().remove(actual).commit();
                                return;
                            }
                            registered = actual;
                            failure="PCへの完了通知に失敗。双方の登録状態を確認してください";
                            out.write(2); out.flush();
                            failure="";
                            return;
                        }
                        socket.setSoTimeout(125000);
                        forward(raw, in, out);
                    } finally { timeout.cancel(false); }
                } catch (IOException | GeneralSecurityException bad) {
                    if (closed) return;
                    if (!enroll || failure.isEmpty()) failure = "TLS認証・通信失敗。登録鍵、方式、LANを確認";
                    if (enroll) {
                        if(failure.startsWith("Q2")) failure+=" ("+bad.getClass().getSimpleName()+")";
                        throw bad;
                    }
                    Thread.sleep(150);
                } finally { active = null; }
            }
        }
    }

    private static void shutdown(FileDescriptor fd) {
        if (fd != null) try { Os.shutdown(fd, OsConstants.SHUT_RDWR); } catch (Exception ignored) {}
    }

    // No localhost listener on the headset. The C worker sees only authenticated bytes.
    private void forward(Socket raw, InputStream in, OutputStream out) throws Exception {
        ParcelFileDescriptor[] pipe = ParcelFileDescriptor.createSocketPair();
        try (ParcelFileDescriptor nativeEnd = pipe[0]; ParcelFileDescriptor javaEnd = pipe[1]) {
            FileDescriptor fd = javaEnd.getFileDescriptor();
            bridge = fd;
            if (closed) return;
            Thread upload = new Thread(() -> {
                byte[] buf = new byte[16384];
                try {
                    int n;
                    while ((n = in.read(buf)) > 0) {
                        for (int pos=0; pos<n;) {
                            int k=Os.write(fd,buf,pos,n-pos);
                            if (k<=0) throw new IOException();
                            pos+=k;
                        }
                    }
                } catch (Exception ignored) {} finally { shutdown(fd); }
            }, "TLS-in");
            Thread download = new Thread(() -> {
                byte[] buf = new byte[16384];
                try {
                    int n;
                    while ((n=Os.read(fd,buf,0,buf.length))>0) {
                        ScheduledFuture<?> timeout=deadlines.schedule(() -> quiet(raw),5,TimeUnit.SECONDS);
                        try { out.write(buf,0,n); out.flush(); } finally { timeout.cancel(false); }
                    }
                } catch (Exception ignored) {} finally { shutdown(fd); }
            }, "TLS-out");
            upload.start();
            download.start();
            try { Native.exchange(nativeEnd.getFd()); }
            finally {
                shutdown(nativeEnd.getFileDescriptor());
                download.join(5500);
                quiet(raw);
                shutdown(fd);
                upload.join();
                download.join();
            }
        } finally { bridge = null; }
    }

    private static void quiet(Closeable c) {
        if (c != null) try { c.close(); } catch (IOException ignored) {}
    }

    public void close() {
        closed = true;
        quiet(listener);
        quiet(active);
        shutdown(bridge);
    }
}
