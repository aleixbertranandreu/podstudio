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
static NTSTATUS PodStudioL2capStartAsyncRead(_In_ PPODSTUDIO_FILE_CONTEXT FileCtx);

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
    WDF_REQUEST_SEND_OPTIONS_SET_TIMEOUT(&opts, WDF_REL_TIMEOUT_IN_SEC(TimeoutSec));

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

static VOID
PodStudioL2capAsyncReadComplete(
    _In_ WDFREQUEST  Request,
    _In_ WDFIOTARGET Target,
    _In_ PWDF_REQUEST_COMPLETION_PARAMS Params,
    _In_ WDFCONTEXT  Context
)
{
    UNREFERENCED_PARAMETER(Target);

    PPODSTUDIO_FILE_CONTEXT fileCtx = (PPODSTUDIO_FILE_CONTEXT)Context;
    NTSTATUS status = Params->IoStatus.Status;
    BOOLEAN keepReading = FALSE;

    if (fileCtx == NULL) {
        return;
    }

    if (NT_SUCCESS(status) && fileCtx->AsyncReadBrb != NULL) {
        ULONG bytes = fileCtx->AsyncReadBrb->BrbL2caAclTransfer.BufferSize;
        if (bytes > 0 && bytes <= PODSTUDIO_MAX_PACKET_SIZE) {
            PodStudioL2capDeliverRx(fileCtx, fileCtx->AsyncReadBuf, bytes);
        }
    }

    WdfSpinLockAcquire(fileCtx->StateLock);
    fileCtx->AsyncReadActive = FALSE;
    keepReading = fileCtx->ChannelConnected && (NT_SUCCESS(status) || status == STATUS_TIMEOUT);
    WdfSpinLockRelease(fileCtx->StateLock);

    if (keepReading) {
        WDF_REQUEST_REUSE_PARAMS reuse;
        WDF_REQUEST_REUSE_PARAMS_INIT(&reuse, WDF_REQUEST_REUSE_NO_FLAGS, STATUS_SUCCESS);
        if (NT_SUCCESS(WdfRequestReuse(Request, &reuse))) {
            (VOID)PodStudioL2capStartAsyncRead(fileCtx);
        }
    }
}

static NTSTATUS
PodStudioL2capStartAsyncRead(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx
)
{
    PPODSTUDIO_DEVICE_CONTEXT devCtx = FileCtx->DevCtx;
    L2CAP_CHANNEL_HANDLE handle = NULL;
    BTH_ADDR remoteAddr = 0;

    WdfSpinLockAcquire(FileCtx->StateLock);
    if (!FileCtx->ChannelConnected || FileCtx->ChannelHandle == NULL || FileCtx->AsyncReadActive) {
        WdfSpinLockRelease(FileCtx->StateLock);
        return STATUS_SUCCESS;
    }
    handle = FileCtx->ChannelHandle;
    remoteAddr = FileCtx->RemoteAddress;
    FileCtx->AsyncReadActive = TRUE;
    WdfSpinLockRelease(FileCtx->StateLock);

    if (FileCtx->AsyncReadRequest == NULL || FileCtx->AsyncReadBrb == NULL || FileCtx->AsyncReadBrbMem == NULL) {
        WdfSpinLockAcquire(FileCtx->StateLock);
        FileCtx->AsyncReadActive = FALSE;
        WdfSpinLockRelease(FileCtx->StateLock);
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    PBRB brb = FileCtx->AsyncReadBrb;
    devCtx->ProfileDrvInterface.BthInitializeBrb(brb, BRB_L2CA_ACL_TRANSFER);
    brb->BrbL2caAclTransfer.BtAddress = remoteAddr;
    brb->BrbL2caAclTransfer.ChannelHandle = handle;
    brb->BrbL2caAclTransfer.TransferFlags = ACL_TRANSFER_DIRECTION_IN | ACL_SHORT_TRANSFER_OK;
    brb->BrbL2caAclTransfer.BufferSize = PODSTUDIO_MAX_PACKET_SIZE;
    brb->BrbL2caAclTransfer.Buffer = FileCtx->AsyncReadBuf;
    brb->BrbL2caAclTransfer.BufferMDL = NULL;

    NTSTATUS status = WdfIoTargetFormatRequestForInternalIoctlOthers(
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
    if (!NT_SUCCESS(status)) {
        WdfSpinLockAcquire(FileCtx->StateLock);
        FileCtx->AsyncReadActive = FALSE;
        WdfSpinLockRelease(FileCtx->StateLock);
        return status;
    }

    WdfRequestSetCompletionRoutine(
        FileCtx->AsyncReadRequest,
        PodStudioL2capAsyncReadComplete,
        FileCtx
    );

    if (!WdfRequestSend(FileCtx->AsyncReadRequest, devCtx->IoTarget, WDF_NO_SEND_OPTIONS)) {
        status = WdfRequestGetStatus(FileCtx->AsyncReadRequest);
        WdfSpinLockAcquire(FileCtx->StateLock);
        FileCtx->AsyncReadActive = FALSE;
        WdfSpinLockRelease(FileCtx->StateLock);
        return status;
    }

    return STATUS_SUCCESS;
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

    if (!devCtx->InterfaceReady || devCtx->ProfileDrvInterface.BthAllocateBrb == NULL) {
        return STATUS_DEVICE_NOT_READY;
    }

    if (FileCtx->ChannelConnected) {
        PodStudioL2capDisconnect(FileCtx);
    }

    USHORT targetMtu = (Mtu >= L2CAP_MIN_MTU && Mtu <= PODSTUDIO_MAX_PACKET_SIZE)
        ? Mtu
        : PODSTUDIO_MAX_PACKET_SIZE;

    brb = devCtx->ProfileDrvInterface.BthAllocateBrb(BRB_L2CA_OPEN_CHANNEL, PODSTUDIO_POOL_TAG);
    if (brb == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    brb->BrbL2caOpenChannel.BtAddress = RemoteAddr;
    brb->BrbL2caOpenChannel.Psm = (Psm != 0) ? Psm : PODSTUDIO_AAP_PSM;
    brb->BrbL2caOpenChannel.ChannelFlags = CF_ROLE_EITHER;
    brb->BrbL2caOpenChannel.ConfigOut.Flags = CFG_MTU;
    brb->BrbL2caOpenChannel.ConfigOut.Mtu.Max = targetMtu;
    brb->BrbL2caOpenChannel.ConfigOut.Mtu.Min = L2CAP_MIN_MTU;
    brb->BrbL2caOpenChannel.ConfigOut.Mtu.Preferred = targetMtu;
    brb->BrbL2caOpenChannel.ConfigIn.Flags = CFG_MTU;
    brb->BrbL2caOpenChannel.ConfigIn.Mtu.Max = targetMtu;
    brb->BrbL2caOpenChannel.ConfigIn.Mtu.Min = L2CAP_MIN_MTU;
    brb->BrbL2caOpenChannel.ConfigIn.Mtu.Preferred = targetMtu;
    brb->BrbL2caOpenChannel.CallbackFlags = CALLBACK_DISCONNECT;
    brb->BrbL2caOpenChannel.Callback = PodStudioL2capIndicationCallback;
    brb->BrbL2caOpenChannel.CallbackContext = FileCtx;
    brb->BrbL2caOpenChannel.ReferenceObject = WdfDeviceWdmGetDeviceObject(devCtx->Device);

    status = PodStudioSubmitBrbSync(devCtx, brb, 5);
    if (NT_SUCCESS(status)) {
        // Prepare reusable async read request & BRB for continuous inbound RX
        if (FileCtx->AsyncReadRequest == NULL) {
            WDF_OBJECT_ATTRIBUTES reqAttrs;
            WDF_OBJECT_ATTRIBUTES_INIT(&reqAttrs);
            reqAttrs.ParentObject = devCtx->Device;
            status = WdfRequestCreate(&reqAttrs, devCtx->IoTarget, &FileCtx->AsyncReadRequest);
        }
        if (NT_SUCCESS(status) && FileCtx->AsyncReadBrb == NULL) {
            FileCtx->AsyncReadBrb = devCtx->ProfileDrvInterface.BthAllocateBrb(
                BRB_L2CA_ACL_TRANSFER,
                PODSTUDIO_POOL_TAG
            );
            if (FileCtx->AsyncReadBrb == NULL) {
                status = STATUS_INSUFFICIENT_RESOURCES;
            }
        }
        if (NT_SUCCESS(status) && FileCtx->AsyncReadBrbMem == NULL) {
            WDF_OBJECT_ATTRIBUTES memAttrs;
            WDF_OBJECT_ATTRIBUTES_INIT(&memAttrs);
            memAttrs.ParentObject = FileCtx->AsyncReadRequest;
            status = WdfMemoryCreatePreallocated(
                &memAttrs,
                FileCtx->AsyncReadBrb,
                FileCtx->AsyncReadBrb->BrbHeader.Length,
                &FileCtx->AsyncReadBrbMem
            );
        }

        if (NT_SUCCESS(status)) {
            WdfSpinLockAcquire(FileCtx->StateLock);
            FileCtx->ChannelHandle = brb->BrbL2caOpenChannel.ChannelHandle;
            FileCtx->RemoteAddress = RemoteAddr;
            FileCtx->Psm = (Psm != 0) ? Psm : PODSTUDIO_AAP_PSM;
            FileCtx->ChannelConnected = TRUE;
            FileCtx->RxHead = 0;
            FileCtx->RxTail = 0;
            FileCtx->RxCount = 0;
            WdfSpinLockRelease(FileCtx->StateLock);

            (VOID)PodStudioL2capStartAsyncRead(FileCtx);
        } else {
            // Roll back channel if async read allocation failed
            PBRB closeBrb = devCtx->ProfileDrvInterface.BthAllocateBrb(
                BRB_L2CA_CLOSE_CHANNEL,
                PODSTUDIO_POOL_TAG
            );
            if (closeBrb != NULL) {
                closeBrb->BrbL2caCloseChannel.BtAddress = RemoteAddr;
                closeBrb->BrbL2caCloseChannel.ChannelHandle = brb->BrbL2caOpenChannel.ChannelHandle;
                (VOID)PodStudioSubmitBrbSync(devCtx, closeBrb, 3);
                devCtx->ProfileDrvInterface.BthFreeBrb(closeBrb);
            }
        }
    }

    devCtx->ProfileDrvInterface.BthFreeBrb(brb);
    return status;
}

NTSTATUS
PodStudioL2capDisconnect(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx
)
{
    PPODSTUDIO_DEVICE_CONTEXT devCtx = FileCtx->DevCtx;
    L2CAP_CHANNEL_HANDLE handle = NULL;
    BTH_ADDR remoteAddr = 0;

    WdfSpinLockAcquire(FileCtx->StateLock);
    if (FileCtx->ChannelConnected) {
        handle = FileCtx->ChannelHandle;
        remoteAddr = FileCtx->RemoteAddress;
        FileCtx->ChannelHandle = NULL;
        FileCtx->ChannelConnected = FALSE;
    }
    FileCtx->RxHead = 0;
    FileCtx->RxTail = 0;
    FileCtx->RxCount = 0;
    WdfSpinLockRelease(FileCtx->StateLock);

    PodStudioL2capFailPendingRecvs(FileCtx, STATUS_DEVICE_NOT_CONNECTED);

    if (FileCtx->AsyncReadRequest != NULL) {
        WdfRequestCancelSentRequest(FileCtx->AsyncReadRequest);
    }

    NTSTATUS status = STATUS_SUCCESS;
    if (handle != NULL && devCtx->InterfaceReady && devCtx->ProfileDrvInterface.BthAllocateBrb != NULL) {
        PBRB brb = devCtx->ProfileDrvInterface.BthAllocateBrb(
            BRB_L2CA_CLOSE_CHANNEL,
            PODSTUDIO_POOL_TAG
        );
        if (brb != NULL) {
            brb->BrbL2caCloseChannel.BtAddress = remoteAddr;
            brb->BrbL2caCloseChannel.ChannelHandle = handle;
            status = PodStudioSubmitBrbSync(devCtx, brb, 3);
            devCtx->ProfileDrvInterface.BthFreeBrb(brb);
        }
    }

    if (FileCtx->AsyncReadRequest != NULL) {
        WdfObjectDelete(FileCtx->AsyncReadRequest);
        FileCtx->AsyncReadRequest = NULL;
        FileCtx->AsyncReadBrbMem = NULL;
    }
    if (FileCtx->AsyncReadBrb != NULL && devCtx->ProfileDrvInterface.BthFreeBrb != NULL) {
        devCtx->ProfileDrvInterface.BthFreeBrb(FileCtx->AsyncReadBrb);
        FileCtx->AsyncReadBrb = NULL;
    }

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

    if (Length == 0 || Length > PODSTUDIO_MAX_PACKET_SIZE) {
        return STATUS_INVALID_PARAMETER;
    }
    if (!devCtx->InterfaceReady || devCtx->ProfileDrvInterface.BthAllocateBrb == NULL) {
        return STATUS_DEVICE_NOT_READY;
    }

    WdfSpinLockAcquire(FileCtx->StateLock);
    if (!FileCtx->ChannelConnected || FileCtx->ChannelHandle == NULL) {
        WdfSpinLockRelease(FileCtx->StateLock);
        return STATUS_DEVICE_NOT_CONNECTED;
    }
    handle = FileCtx->ChannelHandle;
    remoteAddr = FileCtx->RemoteAddress;
    WdfSpinLockRelease(FileCtx->StateLock);

    PBRB brb = devCtx->ProfileDrvInterface.BthAllocateBrb(
        BRB_L2CA_ACL_TRANSFER,
        PODSTUDIO_POOL_TAG
    );
    if (brb == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    brb->BrbL2caAclTransfer.BtAddress = remoteAddr;
    brb->BrbL2caAclTransfer.ChannelHandle = handle;
    brb->BrbL2caAclTransfer.TransferFlags = ACL_TRANSFER_DIRECTION_OUT;
    brb->BrbL2caAclTransfer.BufferSize = Length;
    brb->BrbL2caAclTransfer.Buffer = Buffer;
    brb->BrbL2caAclTransfer.BufferMDL = NULL;

    NTSTATUS status = PodStudioSubmitBrbSync(devCtx, brb, 4);
    if (NT_SUCCESS(status)) {
        WdfSpinLockAcquire(FileCtx->StateLock);
        FileCtx->TotalTxPackets++;
        WdfSpinLockRelease(FileCtx->StateLock);
    }

    devCtx->ProfileDrvInterface.BthFreeBrb(brb);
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
        WdfSpinLockAcquire(fileCtx->StateLock);
        fileCtx->ChannelConnected = FALSE;
        fileCtx->ChannelHandle = NULL;
        WdfSpinLockRelease(fileCtx->StateLock);
        PodStudioL2capFailPendingRecvs(fileCtx, STATUS_DEVICE_NOT_CONNECTED);
    }
}
