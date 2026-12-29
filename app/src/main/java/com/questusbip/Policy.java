package com.questusbip;

final class Policy {
    static boolean automatic(String configured, String selected, boolean paired, boolean legacy) {
        return !legacy && paired && id(configured) && configured.equals(selected);
    }

    static boolean retry(boolean enabled, boolean stopped, boolean connected, boolean permitted) {
        return enabled && !stopped && (!connected || permitted);
    }
    static final String[] MODES = {"非圧縮", "LZ4（低遅延）", "Zstandard（高速設定）"};

    static boolean id(String value) { return value != null && value.matches("[0-9a-f]{64}"); }
    static boolean label(String value) { return value != null && value.matches("[A-Za-z0-9_-]{1,24}"); }
    static String questName(String key) { return "Quest-" + key.substring(0, 8); }
    static boolean acceptKey(boolean enroll, String selected, String actual, boolean known) {
        if (!id(actual)) return false;
        if (enroll) return !known && (selected.isEmpty() || actual.equals(selected));
        return known && actual.equals(selected);
    }

    static boolean tracker(int vendor, int product) {
        return vendor == 0x0bb4 && product == 0x0321;
    }

    static boolean privateIp(String ip) {
        if (!valid(ip)) return false;
        String[] fields = ip.split("\\.");
        int b = Integer.parseInt(fields[1]);
        return ip.startsWith("10.") || ip.startsWith("192.168.") ||
                (ip.startsWith("172.") && b >= 16 && b <= 31);
    }

    static boolean pcAd(String ip, int port, String version, String modes, String state) {
        return privateIp(ip) && port == 3242 && "2".equals(version) && "012".equals(modes)
                && ("idle".equals(state) || "busy".equals(state));
    }

    static boolean valid(String ip) {
        if (ip == null || ip.length() > 15) return false;
        String[] parts = ip.split("\\.", -1);
        if (parts.length != 4) return false;
        for (String part : parts) {
            if (!part.matches("0|[1-9][0-9]{0,2}") || Integer.parseInt(part) > 255) return false;
        }
        int first = Integer.parseInt(parts[0]);
        return first > 0 && first != 127 && first < 224;
    }
}
