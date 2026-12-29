package com.questusbip;

final class Policy {
    static final String[] MODES = {"非圧縮", "LZ4（低遅延）", "Zstandard（高速設定）"};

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
        return privateIp(ip) && port == 3240 && "1".equals(version) && "012".equals(modes)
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
