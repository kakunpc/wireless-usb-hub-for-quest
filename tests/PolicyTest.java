package com.questusbip;

public class PolicyTest {
    public static void main(String[] args) {
        assert Policy.valid("192.168.0.255");
        for (String ip : new String[]{null, "", "1", "1.2.3.4 ", "1.01.2.3", "0.0.0.0",
                "127.0.0.1", "224.1.1.1", "10.0.0.256", "::1", "example.com"}) assert !Policy.valid(ip);
        assert Policy.pcAd("192.168.1.2",3240,"1","012","idle");
        assert Policy.pcAd("172.31.0.4",3240,"1","012","busy");
        for (String ip : new String[]{"8.8.8.8","172.32.0.4","127.0.0.1","::1",null})
            assert !Policy.pcAd(ip,3240,"1","012","idle");
        assert !Policy.pcAd("10.0.0.1",3241,"1","012","idle");
        assert !Policy.pcAd("10.0.0.1",3240,"2","012","idle");
        assert !Policy.pcAd("10.0.0.1",3240,"1","012","unknown");
        assert Policy.tracker(0xbb4, 0x321);
        assert !Policy.tracker(0xbb4, 0x322);
        assert !Policy.tracker(0, 0x321);
    }
}
