// Copyright (c) Tailscale Inc & AUTHORS
// SPDX-License-Identifier: BSD-3-Clause

package com.tailscale.ipn;

import android.content.Context;

import androidx.annotation.NonNull;
import androidx.work.ForegroundInfo;
import androidx.work.Worker;
import androidx.work.WorkerParameters;

import io.github.host39.ztnet.Firewall;

/**
 * A worker that exists to support IPNReceiver.
 */
public final class StopVPNWorker extends Worker {

    public StopVPNWorker(
            Context appContext,
            WorkerParameters workerParams) {
        super(appContext, workerParams);
    }

    @NonNull
    @Override
    public ForegroundInfo getForegroundInfo() {
        return WorkerForegroundInfoKt.workerForegroundInfo();
    }

    @NonNull
    @Override
    public Result doWork() {
        // ZTNET firewall: another app's disconnect leaves the rules in force.
        Firewall.disconnect(getApplicationContext());
        return Result.success();
    }
}
