package com.questusbip;

import android.content.Context;
import android.net.*;
import android.net.nsd.*;
import android.os.*;
import android.net.wifi.WifiManager;
import java.net.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.function.IntConsumer;

/** All state, including late callbacks from the platform, is serialized on main. */
final class Lan {
    private static final String PC = "_qusb-pc._tcp";
    private static final String QUEST = "_qusb-hmd._tcp";
    private String own = "", error = "", advertising = "準備中";
    private WifiManager.MulticastLock lock;
    private volatile DatagramSocket udp;
    private int generation;
    boolean pairing;
    private final Map<String,String> peers = new LinkedHashMap<>();
    private final Map<String,String> names = new HashMap<>();
    private final Handler main = new Handler(Looper.getMainLooper());
    private final NsdManager nsd;
    private final ConnectivityManager networks;
    private final Context app;
    private String local;
    private IntConsumer count = n -> {};
    private static Lan instance;
    private int owners;

    static Lan get(Context context) {
        if (instance == null) instance = new Lan(context.getApplicationContext());
        return instance;
    }

    void listen(IntConsumer change) {
        count = change;
        count.accept(computers().length);
    }

    private final Map<String, NsdServiceInfo> pending = new LinkedHashMap<>();
    private final Map<String, NsdServiceInfo> seen = new HashMap<>();
    private Search search;
    private Announcement announcement;
    private NsdServiceInfo resolving;
    private String signature = "";
    private Network network;
    private boolean running;
    private long refreshAt;

    private Lan(Context context) {
        app = context;
        new Thread(() -> {
            try {
                String key = Pairing.identity();
                main.post(() -> own = key);
            } catch (Exception ex) { main.post(() -> error = "端末鍵を準備できません"); }
        },"TLS-key").start();
        nsd = context.getSystemService(NsdManager.class);
        networks = context.getSystemService(ConnectivityManager.class);
    }

    String[] computers() {
        Set<String> ids = new LinkedHashSet<>(Pairing.store(app).getAll().keySet());
        ids.addAll(peers.values());
        return ids.stream().filter(Policy::id).toArray(String[]::new);
    }
    String title(String id) {
        if (!Policy.id(id)) return "PCを選択";
        boolean saved = Pairing.store(app).contains(id);
        String name = saved ? Pairing.store(app).getString(id,"PC") : names.getOrDefault(id,"PC");
        return name + "  ·  " + id.substring(0,8) + (saved ? " 登録済" : " 未登録")
                + (peers.containsValue(id) ? " / 検出" : " / 検出待ち");
    }
    String report() {
        String name = own.isEmpty() ? "鍵準備中" : Policy.questName(own);
        return name + " · " + (local==null ? "Wi-FiのIPv4なし。VPNを確認" : local + " / 広告 " + advertising)
                + "\nPC " + new HashSet<>(peers.values()).size() + "件 " + error
                + (udp!=null ? " / UDP探索中" : "")
                + (peers.isEmpty() ? "\nPCのPrivate設定・UDP 5353・端末分離を確認。両画面のUDP探索も利用できます" : "");
    }
    String local() { return local; }
    void refresh() {
        error = "";
        resetSearch(); withdraw();
        main.removeCallbacks(tick);
        tick.run();
    }

    static Network wifi(Context app) {
        ConnectivityManager cm=app.getSystemService(ConnectivityManager.class);
        Network active=cm.getActiveNetwork();
        if (wifiAddress(app, active)!=null) return active;
        for (Network n:cm.getAllNetworks()) if (wifiAddress(app,n)!=null) return n;
        return null;
    }

    private void stopUdp() {
        generation++;
        if (udp!=null) udp.close();
        udp=null;
    }

    // Explicit 60-second opt-in. Never scan addresses. Accept only directly
    // connected IPv4 sources on the chosen Wi-Fi link and answer by unicast.
    void fallback() {
        stopUdp();
        if (network==null) { error="Wi-Fi未接続"; return; }
        int token=generation;
        Network link=network;
        LinkProperties properties=networks.getLinkProperties(link);
        if (properties==null) return;
        new Thread(() -> {
            try (DatagramSocket socket=new DatagramSocket(null)) {
                socket.setReuseAddress(false);
                link.bindSocket(socket);
                socket.bind(new InetSocketAddress(3243));
                socket.setSoTimeout(1000);
                main.post(() -> { if(token==generation) udp=socket; else socket.close(); });
                long expires=SystemClock.elapsedRealtime()+60000;
                byte[] data=new byte[224];
                while(!socket.isClosed() && SystemClock.elapsedRealtime()<expires) {
                    DatagramPacket pkt=new DatagramPacket(data,data.length);
                    try { socket.receive(pkt); } catch(SocketTimeoutException ex){continue;}
                    InetAddress src=pkt.getAddress();
                    if (!Policy.privateIp(src.getHostAddress())) continue;
                    boolean onLink=false;
                    for (LinkAddress a:properties.getLinkAddresses())
                        if (a.getAddress() instanceof Inet4Address && a.getPrefixLength()>=16 &&
                                new IpPrefix(a.getAddress(),a.getPrefixLength()).contains(src)) onLink=true;
                    if (!onLink) continue;
                    String[] f=new String(data,0,pkt.getLength(),StandardCharsets.US_ASCII).split("[|]",-1);
                    if (f.length!=4 || !f[0].equals("QPC2") || !Policy.id(f[1]) ||
                            !Policy.label(f[2]) || !f[3].matches("[0-9a-f]{16}")) continue;
                    int port=pkt.getPort();
                    main.post(() -> {
                        if (token!=generation || own.isEmpty() || peers.size()>=64) return;
                        peers.put("udp:"+f[1],f[1]); names.put(f[1],f[2]);
                        String reply="QHM2|"+own+"|"+Policy.questName(own)+"|"+f[3]+"|"+state()+"|"+mode();
                        byte[] answer=reply.getBytes(StandardCharsets.US_ASCII);
                        new Thread(() -> {
                            try { socket.send(new DatagramPacket(answer,answer.length,src,port)); }
                            catch(Exception ignored) {}
                        },"LAN-reply").start();
                    });
                    Thread.sleep(250);
                }
            } catch(Exception e) { main.post(() -> { if (token==generation) error="UDP 3243を利用できません"; }); }
            finally { main.post(() -> { if (token==generation) {
                udp=null; peers.keySet().removeIf(k -> k.startsWith("udp:"));
            }}); }
        },"LAN-search").start();
    }

    private String state(){
        return pairing ? "pair" : UsbIpService.connectionState==2 ? "busy" :
            UsbIpService.connectionState==1 && !UsbIpService.legacy ? "ready" : "idle";
    }
    private int mode(){return UsbIpService.running ? UsbIpService.activeMode : 0;}

    void start() {
        if (owners++ != 0) return;
        try {
            lock=app.getSystemService(WifiManager.class).createMulticastLock("qusb:nsd");
            lock.acquire();
        } catch(RuntimeException ex) {error="マルチキャスト受信ロック失敗";}
        running = true;
        tick.run();
    }

    void stop() {
        if (--owners != 0) return;
        stopUdp();
        if (lock!=null && lock.isHeld()) lock.release();
        running = false;
        main.removeCallbacks(tick);
        resetSearch();
        withdraw();
    }

    static String wifiAddress(Context context, Network net) {
        ConnectivityManager networks = context.getSystemService(ConnectivityManager.class);
        if (net == null) return null;
        NetworkCapabilities caps = networks.getNetworkCapabilities(net);
        LinkProperties props = networks.getLinkProperties(net);
        if (caps == null || caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN) || !caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) || props == null) return null;
        for (LinkAddress a : props.getLinkAddresses())
            if (Policy.privateIp(a.getAddress().getHostAddress())) return a.getAddress().getHostAddress();
        return null;
    }

    private final Runnable tick = new Runnable() {
        public void run() {
            if (!running) return;
            try {
                Network next = wifi(app);
                String ip = wifiAddress(app, next);
                if (ip == null) next = null;
                if (!Objects.equals(network, next) || !Objects.equals(ip, local)) {
                    stopUdp();
                    local = ip;
                    resetSearch();
                    withdraw();
                    network = next;
                }
                if (network != null && nsd != null) {
                    if (SystemClock.elapsedRealtime() >= refreshAt) resetSearch();
                    if (search == null) {
                        search = new Search();
                        refreshAt = SystemClock.elapsedRealtime() + 60000;
                        if (Build.VERSION.SDK_INT>=33)
                            nsd.discoverServices(PC,NsdManager.PROTOCOL_DNS_SD,network,app.getMainExecutor(),search);
                        else nsd.discoverServices(PC, NsdManager.PROTOCOL_DNS_SD, search);
                    }
                    if (own.isEmpty()) { main.postDelayed(this, 2000); return; }
                    String state = state();
                    int method = UsbIpService.running ? UsbIpService.activeMode : 0;
                    String key = state + "-" + method;
                    if (!signature.equals(key)) {
                        withdraw();
                        NsdServiceInfo info = new NsdServiceInfo();
                        info.setServiceName(Policy.questName(own));
                        info.setServiceType(QUEST);
                        info.setPort(3242);
                        info.setAttribute("id",own);
                        info.setAttribute("name",Policy.questName(own));
                        info.setAttribute("v", "2");
                        info.setAttribute("modes", "012");
                        info.setAttribute("mode", Integer.toString(method));
                        info.setAttribute("state", state);
                        if (Build.VERSION.SDK_INT >= 33) info.setNetwork(network);
                        announcement = new Announcement();
                        nsd.registerService(info, NsdManager.PROTOCOL_DNS_SD, announcement);
                        signature = key;
                    }
                }
            } catch (RuntimeException unavailable) {
                error="NSD権限・Wi-Fiを確認";
                resetSearch();
                withdraw();
            }
            main.postDelayed(this, 2000);
        }
    };

    private void withdraw() {
        Announcement old = announcement;
        announcement = null;
        signature = "";
        if (old != null) try { nsd.unregisterService(old); } catch (RuntimeException ignored) {}
    }

    private final class Announcement implements NsdManager.RegistrationListener {
        public void onRegistrationFailed(NsdServiceInfo info, int error) {
            main.post(() -> { if (announcement == this) { announcement = null; signature = ""; advertising="失敗 "+error; } });
        }
        public void onServiceRegistered(NsdServiceInfo info) {main.post(() -> {if (announcement==this) advertising="登録済";});}
        public void onServiceUnregistered(NsdServiceInfo info) {}
        public void onUnregistrationFailed(NsdServiceInfo info, int error) {}
    }

    private void resetSearch() {
        Search old = search;
        search = null;
        if (old != null) try { nsd.stopServiceDiscovery(old); } catch (RuntimeException ignored) {}
        seen.clear();
        pending.clear();
        peers.keySet().removeIf(k -> !k.startsWith("udp:"));
        names.keySet().retainAll(peers.values());
        resolving = null;
        count.accept(0);
    }

    private final class Search implements NsdManager.DiscoveryListener {
        public void onDiscoveryStarted(String type) {}
        public void onDiscoveryStopped(String type) {}
        public void onStopDiscoveryFailed(String type, int error) {}
        public void onStartDiscoveryFailed(String type, int error) {
            main.post(() -> { if (search == this) { Lan.this.error="探索失敗 "+error; resetSearch(); } });
        }
        public void onServiceFound(NsdServiceInfo info) {
            main.post(() -> {
                if (search != this || seen.size() >= 32) return;
                if (Build.VERSION.SDK_INT >= 33 && info.getNetwork() != null && !info.getNetwork().equals(network)) return;
                String name = info.getServiceName();
                seen.put(name, info);
                pending.put(name, info);
                resolveNext();
            });
        }
        public void onServiceLost(NsdServiceInfo info) {
            main.post(() -> {
                if (search != this) return;
                String name = info.getServiceName();
                pending.remove(name);
                seen.remove(name);
                peers.remove(name);
                count.accept(computers().length);
            });
        }
    }

    private static String txt(NsdServiceInfo info, String key) {
        byte[] value = info.getAttributes().get(key);
        return value == null ? "" : new String(value, StandardCharsets.US_ASCII);
    }

    // Older Android releases allow only one concurrent resolution.
    private void resolveNext() {
        if (resolving != null || pending.isEmpty() || search == null) return;
        String name = pending.keySet().iterator().next();
        NsdServiceInfo request = pending.remove(name);
        resolving = request;
        NsdManager.ResolveListener callback = new NsdManager.ResolveListener() {
            public void onResolveFailed(NsdServiceInfo info, int error) { main.post(() -> { if (resolving==request) Lan.this.error="解決失敗 "+error; }); complete(null); }
            public void onServiceResolved(NsdServiceInfo info) { complete(info); }
            private void complete(NsdServiceInfo info) {
                main.post(() -> {
                    if (resolving != request) return;
                    resolving = null;
                    if (seen.get(name) == request && info != null) {
                        Set<String> ips = new HashSet<>();
                        List<InetAddress> addresses = Build.VERSION.SDK_INT >= 34
                                ? info.getHostAddresses() : Collections.singletonList(info.getHost());
                        for (InetAddress a : addresses) {
                            if (!(a instanceof Inet4Address)) continue;
                            String ip = a.getHostAddress();
                            if (Policy.pcAd(ip, info.getPort(), txt(info,"v"), txt(info,"modes"), txt(info,"state")))
                                ips.add(ip);
                        }
                        String id=txt(info,"id"), label=txt(info,"name");
                        if(!ips.isEmpty() && Policy.id(id) && Policy.label(label)) {
                            peers.put(name,id); names.put(id,label); error="";
                        } else { peers.remove(name); error="旧版またはIPv4・広告形式が不一致"; }
                        count.accept(computers().length);
                    }
                    resolveNext();
                });
            }
        };
        try { nsd.resolveService(request, callback); }
        catch (RuntimeException e) { callback.onResolveFailed(request, -1); }
        main.postDelayed(() -> { if (resolving == request) callback.onResolveFailed(request, -1); }, 6000);
    }
}
