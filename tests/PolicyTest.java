package com.questusbip;

public class PolicyTest {
    public static void main(String[] args) {
        assert Policy.valid("192.168.0.255");
        for (String ip : new String[]{null, "", "1", "1.2.3.4 ", "1.01.2.3", "0.0.0.0",
                "127.0.0.1", "224.1.1.1", "10.0.0.256", "::1", "example.com"}) assert !Policy.valid(ip);
        assert Policy.pcAd("192.168.1.2",3242,"2","012","idle");
        assert Policy.pcAd("172.31.0.4",3242,"2","012","busy");
        for (String ip : new String[]{"8.8.8.8","172.32.0.4","127.0.0.1","::1",null})
            assert !Policy.pcAd(ip,3242,"2","012","idle");
        assert !Policy.pcAd("10.0.0.1",3241,"1","012","idle");
        assert !Policy.pcAd("10.0.0.1",3242,"1","012","idle");
        assert !Policy.pcAd("10.0.0.1",3242,"2","012","unknown");
        String key="a".repeat(64), fake="b".repeat(64);
        assert Policy.automatic(key,key,true,false);
        assert !Policy.automatic(key,fake,true,false);
        assert !Policy.automatic(key,key,false,false);
        assert !Policy.automatic(key,key,true,true);
        assert !Policy.automatic("","",true,false);
        assert Policy.retry(true,false,false,false);
        assert Policy.retry(true,false,true,true);
        assert !Policy.retry(true,false,true,false);
        assert !Policy.retry(true,true,true,true);
        assert !Policy.retry(false,false,false,false);
        assert Policy.acceptKey(true,"",key,false);
        assert !Policy.acceptKey(true,key,fake,false);
        assert !Policy.acceptKey(true,key,key,true);
        assert Policy.acceptKey(false,key,key,true);
        assert !Policy.acceptKey(false,key,fake,true);
        assert !Policy.acceptKey(false,key,key,false);
        assert !Policy.acceptKey(false,"",key,true);
        assert Policy.label("PC-1") && !Policy.label("bad|pc");
        assert Policy.tracker(0xbb4, 0x321);
        assert !Policy.tracker(0xbb4, 0x322);
        assert !Policy.tracker(0, 0x321);
    }
}
