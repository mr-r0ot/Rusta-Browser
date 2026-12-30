package com.rusta.browser;

import android.os.Bundle;

public class PrivateActivity extends MainActivity {
    @Override
    protected boolean isPrivateMode() { return true; }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
    }
}
