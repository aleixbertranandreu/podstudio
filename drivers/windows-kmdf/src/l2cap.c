/*++
Module Name:
    l2cap.c

Abstract:
    Kernel-mode multi-PSM Bluetooth L2CAP channel lifecycle using Windows BRB
    (`BRB_L2CA_OPEN_CHANNEL`, continuous async `BRB_L2CA_ACL_TRANSFER` IN into
    a 32-slot RxRing + WDF manual PendingRecvQueue, and `BRB_L2CA_CLOSE_CHANNEL`).
--*/

#include "driver.h"

static EVT_WDF_REQUEST_COMPLETION_ROUTINE PodStudioL2capAsyncReadComplete;
static VOID PodStudioL2capSendRead(_In_ PPODSTUDIO_FILE_CONTEXT FileCtx);

// Waits for the stack to finish with the BRB. TimeoutSec 0 waits for as long as it takes.
static NTSTATUS
PodStudioSubmitBrbSync(
    _In_ PPODSTUDIO_DEVICE_CONTEXT DevCtx,
    _In_ PBRB Brb,
    _In_ LONG TimeoutSec
)
{
    WDF_MEMORY_DESCRIPTOR memDesc;
    WDF_REQUEST_SEND_OPTIONS opts;

    WDF_MEMORY_DESCRIPTOR_INIT_BUFFER(&memDesc, Brb, Brb->BrbHeader.Length);
    WDF_REQUEST_SEND_OPTIONS_INIT(&opts, WDF_REQUEST_SEND_OPTION_SYNCHRONOUS);
    if (TimeoutSec > 0) {
        WDF_REQUEST_SEND_OPTIONS_SET_TIMEOUT(&opts, WDF_REL_TIMEOUT_IN_SEC(TimeoutSec));
    }

    return WdfIoTargetSendInternalIoctlOthersSynchronously(
        DevCtx->IoTarget,
        NULL,
        IOCTL_INTERNAL_BTH_SUBMIT_BRB,
        &memDesc,
        NULL,
        NULL,
        &opts,
        NULL
    );
}

VOID
PodStudioL2capFailPendingRecvs(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx,
    _In_ NTSTATUS FailStatus
)
{
    WDFREQUEST pendingReq = NULL;
    while (NT_SUCCESS(WdfIoQueueRetrieveNextRequest(FileCtx->PendingRecvQueue, &pendingReq))) {
        WdfRequestCompleteWithInformation(pendingReq, FailStatus, 0);
    }
}

VOID
PodStudioL2capDeliverRx(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx,
    _In_reads_bytes_(Length) const UCHAR* Data,
    _In_ ULONG Length
)
{
    if (Length == 0 || Length > PODSTUDIO_MAX_PACKET_SIZE) {
        return;
    }

    WDFREQUEST pendingReq = NULL;
    WdfSpinLockAcquire(FileCtx->StateLock);
    if (!NT_SUCCESS(WdfIoQueueRetrieveNextRequest(FileCtx->PendingRecvQueue, &pendingReq))) {
        pendingReq = NULL;
        // No pending user-mode RECV: enqueue in the 32-slot RxRing (dropping oldest on overflow).
        if (FileCtx->RxCount == PODSTUDIO_RX_RING_SLOTS) {
            FileCtx->RxHead = (FileCtx->RxHead + 1) % PODSTUDIO_RX_RING_SLOTS;
            FileCtx->RxCount--;
        }
        PPODSTUDIO_RX_SLOT slot = &FileCtx->RxRing[FileCtx->RxTail];
        slot->Length = Length;
        RtlCopyMemory(slot->Data, Data, Length);
        FileCtx->RxTail = (FileCtx->RxTail + 1) % PODSTUDIO_RX_RING_SLOTS;
        FileCtx->RxCount++;
    }
    FileCtx->TotalRxPackets++;
    WdfSpinLockRelease(FileCtx->StateLock);

    if (pendingReq != NULL) {
        PVOID outBuf = NULL;
        size_t outLen = 0;
        NTSTATUS st = WdfRequestRetrieveOutputBuffer(pendingReq, 1, &outBuf, &outLen);
        if (NT_SUCCESS(st)) {
            ULONG copyLen = (Length > (ULONG)outLen) ? (ULONG)outLen : Length;
            RtlCopyMemory(outBuf, Data, copyLen);
            WdfRequestCompleteWithInformation(pendingReq, STATUS_SUCCESS, copyLen);
        } else {
            WdfRequestCompleteWithInformation(pendingReq, st, 0);
        }
    }
}

// The read won't be sent again. The last thing that touches the context: after this, whoever
// waits in PodStudioL2capCloseLocked frees the BRB and the handle may go away.
static VOID
PodStudioL2capReadEnded(_In_ PPODSTUDIO_FILE_CONTEXT FileCtx)
{
    KeSetEvent(&FileCtx->ReadStopped, IO_NO_INCREMENT, FALSE);
}

static VOID
PodStudioL2capAsyncReadComplete(
    _In_ WDFREQUEST  Request,
    _In_ WDFIOTARGET Target,
    _In_ PWDF_REQUEST_COMPLETION_PARAMS Params,
    _In_ WDFCONTEXT  Context
)
{
    UNREFERENCED_PARAMETER(Request);
    UNREFERENCED_PARAMETER(Target);

    PPODSTUDIO_FILE_CONTEXT fileCtx = (PPODSTUDIO_FILE_CONTEXT)Context;

    if (!NT_SUCCESS(Params->IoStatus.Status)) {
        // Cancelled, or the channel is gone: nobody will deliver to those waiting.
        WdfSpinLockAcquire(fileCtx->StateLock);
        fileCtx->ChannelConnected = FALSE;
        WdfSpinLockRelease(fileCtx->StateLock);
        PodStudioL2capFailPendingRecvs(fileCtx, STATUS_DEVICE_NOT_CONNECTED);
        PodStudioL2capReadEnded(fileCtx);
        return;
    }

    PodStudioL2capDeliverRx(
        fileCtx,
        fileCtx->AsyncReadBuf,
        fileCtx->AsyncReadBrb->BrbL2caAclTransfer.BufferSize
    );
    PodStudioL2capSendRead(fileCtx);
}

// Sends the read. ReadStopped is clear from before the first one until the last one ends.
static VOID
PodStudioL2capSendRead(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx
)
{
    PPODSTUDIO_DEVICE_CONTEXT devCtx = FileCtx->DevCtx;
    WDF_REQUEST_REUSE_PARAMS reuse;
    L2CAP_CHANNEL_HANDLE handle;
    BTH_ADDR remoteAddr;
    BOOLEAN connected;
    NTSTATUS status;

    WdfSpinLockAcquire(FileCtx->StateLock);
    connected = FileCtx->ChannelConnected;
    handle = FileCtx->ChannelHandle;
    remoteAddr = FileCtx->RemoteAddress;
    WdfSpinLockRelease(FileCtx->StateLock);

    if (!connected || handle == NULL) {
        PodStudioL2capReadEnded(FileCtx);
        return;
    }

    PBRB brb = FileCtx->AsyncReadBrb;
    devCtx->ProfileDrvInterface.BthReuseBrb(brb, BRB_L2CA_ACL_TRANSFER);
    brb->BrbL2caAclTransfer.BtAddress = remoteAddr;
    brb->BrbL2caAclTransfer.ChannelHandle = handle;
    brb->BrbL2caAclTransfer.TransferFlags = ACL_TRANSFER_DIRECTION_IN | ACL_SHORT_TRANSFER_OK;
    brb->BrbL2caAclTransfer.BufferSize = PODSTUDIO_MAX_PACKET_SIZE;
    brb->BrbL2caAclTransfer.Buffer = FileCtx->AsyncReadBuf;
    brb->BrbL2caAclTransfer.BufferMDL = NULL;

    WDF_REQUEST_REUSE_PARAMS_INIT(&reuse, WDF_REQUEST_REUSE_NO_FLAGS, STATUS_UNSUCCESSFUL);
    status = WdfRequestReuse(FileCtx->AsyncReadRequest, &reuse);
    if (NT_SUCCESS(status)) {
        status = WdfIoTargetFormatRequestForInternalIoctlOthers(
            devCtx->IoTarget,
            FileCtx->AsyncReadRequest,
            IOCTL_INTERNAL_BTH_SUBMIT_BRB,
            FileCtx->AsyncReadBrbMem,
            NULL,
            NULL,
            NULL,
            NULL,
            NULL
        );
    }
    if (NT_SUCCESS(status)) {
        WdfRequestSetCompletionRoutine(
            FileCtx->AsyncReadRequest,
            PodStudioL2capAsyncReadComplete,
            FileCtx
        );
        if (WdfRequestSend(FileCtx->AsyncReadRequest, devCtx->IoTarget, WDF_NO_SEND_OPTIONS)) {
            return;
        }
    }

    WdfSpinLockAcquire(FileCtx->StateLock);
    FileCtx->ChannelConnected = FALSE;
    WdfSpinLockRelease(FileCtx->StateLock);
    PodStudioL2capFailPendingRecvs(FileCtx, STATUS_DEVICE_NOT_CONNECTED);
    PodStudioL2capReadEnded(FileCtx);
}

// The request, BRB and memory for reading. PodStudioL2capCloseLocked frees them.
static NTSTATUS
PodStudioL2capPrepareRead(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx
)
{
    PPODSTUDIO_DEVICE_CONTEXT devCtx = FileCtx->DevCtx;
    WDF_OBJECT_ATTRIBUTES attrs;
    NTSTATUS status;

    FileCtx->AsyncReadBrb = devCtx->ProfileDrvInterface.BthAllocateBrb(
        BRB_L2CA_ACL_TRANSFER,
        PODSTUDIO_POOL_TAG
    );
    if (FileCtx->AsyncReadBrb == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    WDF_OBJECT_ATTRIBUTES_INIT(&attrs);
    attrs.ParentObject = devCtx->Device;
    status = WdfRequestCreate(&attrs, devCtx->IoTarget, &FileCtx->AsyncReadRequest);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    WDF_OBJECT_ATTRIBUTES_INIT(&attrs);
    attrs.ParentObject = FileCtx->AsyncReadRequest;
    return WdfMemoryCreatePreallocated(
        &attrs,
        FileCtx->AsyncReadBrb,
        FileCtx->AsyncReadBrb->BrbHeader.Length,
        &FileCtx->AsyncReadBrbMem
    );
}

// Closes the channel and frees everything about it. With ChannelLock held.
static NTSTATUS
PodStudioL2capCloseLocked(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx
)
{
    PPODSTUDIO_DEVICE_CONTEXT devCtx = FileCtx->DevCtx;
    L2CAP_CHANNEL_HANDLE handle;
    BTH_ADDR remoteAddr;
    NTSTATUS status = STATUS_SUCCESS;

    // From here no read is sent again.
    WdfSpinLockAcquire(FileCtx->StateLock);
    handle = FileCtx->ChannelHandle;
    remoteAddr = FileCtx->RemoteAddress;
    FileCtx->ChannelConnected = FALSE;
    FileCtx->RxHead = 0;
    FileCtx->RxTail = 0;
    FileCtx->RxCount = 0;
    WdfSpinLockRelease(FileCtx->StateLock);

    PodStudioL2capFailPendingRecvs(FileCtx, STATUS_DEVICE_NOT_CONNECTED);

    if (FileCtx->AsyncReadRequest != NULL) {
        // Asked again until it ends: the first one may arrive just before the read is sent.
        LARGE_INTEGER again;
        again.QuadPart = WDF_REL_TIMEOUT_IN_MS(50);
        do {
            WdfRequestCancelSentRequest(FileCtx->AsyncReadRequest);
        } while (KeWaitForSingleObject(
            &FileCtx->ReadStopped, Executive, KernelMode, FALSE, &again) == STATUS_TIMEOUT);
    }

    if (handle != NULL) {
        PBRB brb = FileCtx->CloseBrb;
        brb->BrbL2caCloseChannel.BtAddress = remoteAddr;
        brb->BrbL2caCloseChannel.ChannelHandle = handle;
        // No timeout: the stack keeps this context until the channel is closed. It only fails
        // if the radio is gone, and its channels with it.
        status = PodStudioSubmitBrbSync(devCtx, brb, 0);
        WdfSpinLockAcquire(FileCtx->StateLock);
        FileCtx->ChannelHandle = NULL;
        WdfSpinLockRelease(FileCtx->StateLock);
    }
    if (FileCtx->CloseBrb != NULL) {
        devCtx->ProfileDrvInterface.BthFreeBrb(FileCtx->CloseBrb);
        FileCtx->CloseBrb = NULL;
    }

    if (FileCtx->AsyncReadRequest != NULL) {
        // Takes AsyncReadBrbMem with it. The BRB is ours.
        WdfObjectDelete(FileCtx->AsyncReadRequest);
        FileCtx->AsyncReadRequest = NULL;
        FileCtx->AsyncReadBrbMem = NULL;
    }
    if (FileCtx->AsyncReadBrb != NULL) {
        devCtx->ProfileDrvInterface.BthFreeBrb(FileCtx->AsyncReadBrb);
        FileCtx->AsyncReadBrb = NULL;
    }
    return status;
}

NTSTATUS
PodStudioL2capConnect(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx,
    _In_ BTH_ADDR RemoteAddr,
    _In_ USHORT Psm,
    _In_ USHORT Mtu
)
{
    PPODSTUDIO_DEVICE_CONTEXT devCtx = FileCtx->DevCtx;
    PBRB brb;
    NTSTATUS status;

    if (!devCtx->InterfaceReady) {
        return STATUS_DEVICE_NOT_READY;
    }
    if (Psm == 0) {
        Psm = PODSTUDIO_AAP_PSM;
    }
    // Any program can open this device: only what the headphones' settings need.
    if (Psm != PODSTUDIO_AAP_PSM && Psm != PODSTUDIO_ATT_PSM) {
        return STATUS_INVALID_PARAMETER;
    }
    if (Mtu < L2CAP_MIN_MTU || Mtu > PODSTUDIO_MAX_PACKET_SIZE) {
        Mtu = PODSTUDIO_MAX_PACKET_SIZE;
    }

    WdfWaitLockAcquire(FileCtx->ChannelLock, NULL);
    (VOID)PodStudioL2capCloseLocked(FileCtx);

    brb = devCtx->ProfileDrvInterface.BthAllocateBrb(BRB_L2CA_OPEN_CHANNEL, PODSTUDIO_POOL_TAG);
    if (brb == NULL) {
        WdfWaitLockRelease(FileCtx->ChannelLock);
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    FileCtx->CloseBrb = devCtx->ProfileDrvInterface.BthAllocateBrb(
        BRB_L2CA_CLOSE_CHANNEL,
        PODSTUDIO_POOL_TAG
    );
    if (FileCtx->CloseBrb == NULL) {
        devCtx->ProfileDrvInterface.BthFreeBrb(brb);
        WdfWaitLockRelease(FileCtx->ChannelLock);
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    brb->BrbL2caOpenChannel.BtAddress = RemoteAddr;
    brb->BrbL2caOpenChannel.Psm = Psm;
    brb->BrbL2caOpenChannel.ChannelFlags = CF_ROLE_EITHER;
    brb->BrbL2caOpenChannel.ConfigOut.Flags = CFG_MTU;
    brb->BrbL2caOpenChannel.ConfigOut.Mtu.Max = Mtu;
    brb->BrbL2caOpenChannel.ConfigOut.Mtu.Min = L2CAP_MIN_MTU;
    brb->BrbL2caOpenChannel.ConfigOut.Mtu.Preferred = Mtu;
    brb->BrbL2caOpenChannel.ConfigIn.Flags = CFG_MTU;
    brb->BrbL2caOpenChannel.ConfigIn.Mtu.Max = Mtu;
    brb->BrbL2caOpenChannel.ConfigIn.Mtu.Min = L2CAP_MIN_MTU;
    brb->BrbL2caOpenChannel.ConfigIn.Mtu.Preferred = Mtu;
    brb->BrbL2caOpenChannel.CallbackFlags = CALLBACK_DISCONNECT;
    brb->BrbL2caOpenChannel.Callback = PodStudioL2capIndicationCallback;
    brb->BrbL2caOpenChannel.CallbackContext = FileCtx;
    brb->BrbL2caOpenChannel.ReferenceObject = WdfDeviceWdmGetDeviceObject(devCtx->Device);
    brb->BrbL2caOpenChannel.IncomingQueueDepth = PODSTUDIO_INCOMING_QUEUE;

    WdfSpinLockAcquire(FileCtx->StateLock);
    FileCtx->RemoteAddress = RemoteAddr;
    FileCtx->Psm = Psm;
    // Cleared by the indication if they hang up before we're done here
    FileCtx->ChannelConnected = TRUE;
    WdfSpinLockRelease(FileCtx->StateLock);

    status = PodStudioSubmitBrbSync(devCtx, brb, 5);
    if (NT_SUCCESS(status)) {
        WdfSpinLockAcquire(FileCtx->StateLock);
        FileCtx->ChannelHandle = brb->BrbL2caOpenChannel.ChannelHandle;
        WdfSpinLockRelease(FileCtx->StateLock);

        status = PodStudioL2capPrepareRead(FileCtx);
        if (NT_SUCCESS(status)) {
            KeClearEvent(&FileCtx->ReadStopped);
            PodStudioL2capSendRead(FileCtx);
        }
    }
    devCtx->ProfileDrvInterface.BthFreeBrb(brb);

    if (!NT_SUCCESS(status)) {
        (VOID)PodStudioL2capCloseLocked(FileCtx);
    }
    WdfWaitLockRelease(FileCtx->ChannelLock);
    return status;
}

NTSTATUS
PodStudioL2capDisconnect(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx
)
{
    NTSTATUS status;

    // The handle may have failed to open
    if (FileCtx->ChannelLock == NULL || FileCtx->PendingRecvQueue == NULL) {
        return STATUS_SUCCESS;
    }
    WdfWaitLockAcquire(FileCtx->ChannelLock, NULL);
    status = PodStudioL2capCloseLocked(FileCtx);
    WdfWaitLockRelease(FileCtx->ChannelLock);
    return status;
}

NTSTATUS
PodStudioL2capSend(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx,
    _In_reads_bytes_(Length) PVOID Buffer,
    _In_ ULONG Length
)
{
    PPODSTUDIO_DEVICE_CONTEXT devCtx = FileCtx->DevCtx;
    L2CAP_CHANNEL_HANDLE handle;
    BTH_ADDR remoteAddr;
    BOOLEAN connected;
    NTSTATUS status;

    if (Length == 0 || Length > PODSTUDIO_MAX_PACKET_SIZE) {
        return STATUS_INVALID_PARAMETER;
    }

    WdfWaitLockAcquire(FileCtx->ChannelLock, NULL);

    WdfSpinLockAcquire(FileCtx->StateLock);
    connected = FileCtx->ChannelConnected;
    handle = FileCtx->ChannelHandle;
    remoteAddr = FileCtx->RemoteAddress;
    WdfSpinLockRelease(FileCtx->StateLock);

    if (!devCtx->InterfaceReady || !connected || handle == NULL) {
        WdfWaitLockRelease(FileCtx->ChannelLock);
        return STATUS_DEVICE_NOT_CONNECTED;
    }

    PBRB brb = devCtx->ProfileDrvInterface.BthAllocateBrb(
        BRB_L2CA_ACL_TRANSFER,
        PODSTUDIO_POOL_TAG
    );
    if (brb == NULL) {
        WdfWaitLockRelease(FileCtx->ChannelLock);
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    brb->BrbL2caAclTransfer.BtAddress = remoteAddr;
    brb->BrbL2caAclTransfer.ChannelHandle = handle;
    brb->BrbL2caAclTransfer.TransferFlags = ACL_TRANSFER_DIRECTION_OUT;
    brb->BrbL2caAclTransfer.BufferSize = Length;
    brb->BrbL2caAclTransfer.Buffer = Buffer;
    brb->BrbL2caAclTransfer.BufferMDL = NULL;

    status = PodStudioSubmitBrbSync(devCtx, brb, 4);
    devCtx->ProfileDrvInterface.BthFreeBrb(brb);
    WdfWaitLockRelease(FileCtx->ChannelLock);

    if (NT_SUCCESS(status)) {
        WdfSpinLockAcquire(FileCtx->StateLock);
        FileCtx->TotalTxPackets++;
        WdfSpinLockRelease(FileCtx->StateLock);
    }
    return status;
}

NTSTATUS
PodStudioL2capHandleRecv(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx,
    _In_ WDFREQUEST Request
)
{
    PVOID outBuf = NULL;
    size_t outLen = 0;
    NTSTATUS status = WdfRequestRetrieveOutputBuffer(Request, 1, &outBuf, &outLen);
    if (!NT_SUCCESS(status)) {
        WdfRequestCompleteWithInformation(Request, status, 0);
        return status;
    }

    WdfSpinLockAcquire(FileCtx->StateLock);
    if (FileCtx->RxCount > 0) {
        PPODSTUDIO_RX_SLOT slot = &FileCtx->RxRing[FileCtx->RxHead];
        ULONG copyLen = (slot->Length > (ULONG)outLen) ? (ULONG)outLen : slot->Length;
        RtlCopyMemory(outBuf, slot->Data, copyLen);
        FileCtx->RxHead = (FileCtx->RxHead + 1) % PODSTUDIO_RX_RING_SLOTS;
        FileCtx->RxCount--;
        WdfSpinLockRelease(FileCtx->StateLock);
        WdfRequestCompleteWithInformation(Request, STATUS_SUCCESS, copyLen);
        return STATUS_SUCCESS;
    }

    if (!FileCtx->ChannelConnected) {
        WdfSpinLockRelease(FileCtx->StateLock);
        WdfRequestCompleteWithInformation(Request, STATUS_DEVICE_NOT_CONNECTED, 0);
        return STATUS_DEVICE_NOT_CONNECTED;
    }

    // Queue inside manual queue while holding StateLock to avoid race with DeliverRx
    status = WdfRequestForwardToIoQueue(Request, FileCtx->PendingRecvQueue);
    WdfSpinLockRelease(FileCtx->StateLock);

    if (!NT_SUCCESS(status)) {
        WdfRequestCompleteWithInformation(Request, status, 0);
        return status;
    }
    return STATUS_PENDING;
}

VOID
PodStudioL2capIndicationCallback(
    _In_ PVOID Context,
    _In_ INDICATION_CODE Indication,
    _In_ PINDICATION_PARAMETERS Parameters
)
{
    UNREFERENCED_PARAMETER(Parameters);

    PPODSTUDIO_FILE_CONTEXT fileCtx = (PPODSTUDIO_FILE_CONTEXT)Context;
    if (fileCtx == NULL) {
        return;
    }

    if (Indication == IndicationRemoteDisconnect) {
        // The handle stays: the app's next step, or closing its handle, sends the close that
        // the stack expects.
        WdfSpinLockAcquire(fileCtx->StateLock);
        fileCtx->ChannelConnected = FALSE;
        WdfSpinLockRelease(fileCtx->StateLock);
        PodStudioL2capFailPendingRecvs(fileCtx, STATUS_DEVICE_NOT_CONNECTED);
    }
}
