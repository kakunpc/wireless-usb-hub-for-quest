package com.questusbip;

import android.content.Context;
import android.net.*;
import android.net.nsd.*;
import android.os.*;
import java.net.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.function.IntConsumer;

/** All state, including late callbacks from the platform, is serialized on main. */
final class Lan {
    private static final String PC = "_qusb-pc._tcp";
    private static final String QUEST = "_qusb-hmd._tcp";
    private static final String NAME = "Quest-" + UUID.randomUUID().toString().substring(0, 8);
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
    private final Map<String, Set<String>> peers = new HashMap<>();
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
        nsd = context.getSystemService(NsdManager.class);
        networks = context.getSystemService(ConnectivityManager.class);
    }

    String[] computers() {
        Set<String> names = new TreeSet<>();
        for (Set<String> group : peers.values()) names.addAll(group);
        return names.toArray(new String[0]);
    }

    boolean contains(String address) {
        return Arrays.asList(computers()).contains(address);
    }

    void start() {
        if (owners++ != 0) return;
        running = true;
        tick.run();
    }

    void stop() {
        if (--owners != 0) return;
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
        if (caps == null || !caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) || props == null) return null;
        for (LinkAddress a : props.getLinkAddresses())
            if (Policy.privateIp(a.getAddress().getHostAddress())) return a.getAddress().getHostAddress();
        return null;
    }

    private final Runnable tick = new Runnable() {
        public void run() {
            if (!running) return;
            try {
                Network next = networks.getActiveNetwork();
                String ip = wifiAddress(app, next);
                if (ip == null) next = null;
                if (!Objects.equals(network, next) || !Objects.equals(ip, local)) {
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
                        nsd.discoverServices(PC, NsdManager.PROTOCOL_DNS_SD, search);
                    }
                    int state = UsbIpService.connectionState;
                    int method = UsbIpService.running ? UsbIpService.activeMode : 0;
                    String key = state + "-" + method;
                    if (!signature.equals(key)) {
                        withdraw();
                        NsdServiceInfo info = new NsdServiceInfo();
                        info.setServiceName(NAME);
                        info.setServiceType(QUEST);
                        info.setPort(method == 0 ? 3240 : 3241);
                        info.setAttribute("v", "1");
                        info.setAttribute("modes", "012");
                        info.setAttribute("mode", Integer.toString(method));
                        info.setAttribute("state", state == 2 ? "busy" : state == 1 ? "ready" : "idle");
                        if (Build.VERSION.SDK_INT >= 33) info.setNetwork(network);
                        announcement = new Announcement();
                        nsd.registerService(info, NsdManager.PROTOCOL_DNS_SD, announcement);
                        signature = key;
                    }
                }
            } catch (RuntimeException unavailable) {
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
            main.post(() -> { if (announcement == this) { announcement = null; signature = ""; } });
        }
        public void onServiceRegistered(NsdServiceInfo info) {}
        public void onServiceUnregistered(NsdServiceInfo info) {}
        public void onUnregistrationFailed(NsdServiceInfo info, int error) {}
    }

    private void resetSearch() {
        Search old = search;
        search = null;
        if (old != null) try { nsd.stopServiceDiscovery(old); } catch (RuntimeException ignored) {}
        seen.clear();
        pending.clear();
        peers.clear();
        resolving = null;
        count.accept(0);
    }

    private final class Search implements NsdManager.DiscoveryListener {
        public void onDiscoveryStarted(String type) {}
        public void onDiscoveryStopped(String type) {}
        public void onStopDiscoveryFailed(String type, int error) {}
        public void onStartDiscoveryFailed(String type, int error) {
            main.post(() -> { if (search == this) resetSearch(); });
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
            public void onResolveFailed(NsdServiceInfo info, int error) { complete(null); }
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
                        peers.put(name, ips);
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
