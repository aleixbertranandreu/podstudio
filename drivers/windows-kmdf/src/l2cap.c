/*++
Module Name:
    l2cap.c

Abstract:
    Kernel-mode Bluetooth L2CAP PSM 0x1001 channel lifecycle using Windows BRB
    (`BRB_L2CA_OPEN_CHANNEL`, `BRB_L2CA_ACL_TRANSFER`, `BRB_L2CA_CLOSE_CHANNEL`).
--*/

#include "driver.h"

static NTSTATUS
PodStudioSubmitBrbSync(
    _In_ PPODSTUDIO_DEVICE_CONTEXT DevCtx,
    _In_ PBRB Brb
)
{
    WDF_MEMORY_DESCRIPTOR memDesc;
    WDF_REQUEST_SEND_OPTIONS opts;

    WDF_MEMORY_DESCRIPTOR_INIT_BUFFER(&memDesc, Brb, Brb->BrbHeader.Length);
    WDF_REQUEST_SEND_OPTIONS_INIT(&opts, WDF_REQUEST_SEND_OPTION_SYNCHRONOUS);
    WDF_REQUEST_SEND_OPTIONS_SET_TIMEOUT(&opts, WDF_REL_TIMEOUT_IN_SEC(5));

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

NTSTATUS
PodStudioL2capConnect(
    _In_ PPODSTUDIO_DEVICE_CONTEXT DevCtx,
    _In_ BTH_ADDR RemoteAddr,
    _In_ USHORT Psm
)
{
    PBRB brb;
    NTSTATUS status;

    if (DevCtx->ProfileDrvInterface.BthAllocateBrb == NULL) {
        return STATUS_DEVICE_NOT_READY;
    }

    if (DevCtx->ChannelConnected) {
        PodStudioL2capDisconnect(DevCtx);
    }

    brb = DevCtx->ProfileDrvInterface.BthAllocateBrb(BRB_L2CA_OPEN_CHANNEL, 'SDOP');
    if (brb == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    brb->BrbL2caOpenChannel.BtAddress = RemoteAddr;
    brb->BrbL2caOpenChannel.Psm = (Psm != 0) ? Psm : PODSTUDIO_AAP_PSM;
    brb->BrbL2caOpenChannel.ChannelFlags = CF_ROLE_EITHER;
    brb->BrbL2caOpenChannel.ConfigOut.Flags = CFG_MTU;
    brb->BrbL2caOpenChannel.ConfigOut.Mtu.Max = L2CAP_DEFAULT_MTU;
    brb->BrbL2caOpenChannel.ConfigOut.Mtu.Min = L2CAP_MIN_MTU;
    brb->BrbL2caOpenChannel.ConfigOut.Mtu.Preferred = L2CAP_DEFAULT_MTU;
    brb->BrbL2caOpenChannel.ConfigIn.Flags = CFG_MTU;
    brb->BrbL2caOpenChannel.ConfigIn.Mtu.Max = L2CAP_DEFAULT_MTU;
    brb->BrbL2caOpenChannel.ConfigIn.Mtu.Min = L2CAP_MIN_MTU;
    brb->BrbL2caOpenChannel.ConfigIn.Mtu.Preferred = L2CAP_DEFAULT_MTU;
    brb->BrbL2caOpenChannel.CallbackFlags = CALLBACK_DISCONNECT | CALLBACK_RECV_PACKET;
    brb->BrbL2caOpenChannel.Callback = PodStudioL2capIndicationCallback;
    brb->BrbL2caOpenChannel.CallbackContext = DevCtx;
    brb->BrbL2caOpenChannel.ReferenceObject = WdfDeviceWdmGetDeviceObject(DevCtx->Device);

    status = PodStudioSubmitBrbSync(DevCtx, brb);
    if (NT_SUCCESS(status)) {
        WdfSpinLockAcquire(DevCtx->StateLock);
        DevCtx->ChannelHandle = brb->BrbL2caOpenChannel.ChannelHandle;
        DevCtx->RemoteAddress = RemoteAddr;
        DevCtx->ChannelConnected = TRUE;
        DevCtx->RxHead = 0;
        DevCtx->RxTail = 0;
        DevCtx->RxCount = 0;
        WdfSpinLockRelease(DevCtx->StateLock);
    }

    DevCtx->ProfileDrvInterface.BthFreeBrb(brb);
    return status;
}

NTSTATUS
PodStudioL2capDisconnect(
    _In_ PPODSTUDIO_DEVICE_CONTEXT DevCtx
)
{
    L2CAP_CHANNEL_HANDLE handle = NULL;
    BTH_ADDR remoteAddr = 0;

    WdfSpinLockAcquire(DevCtx->StateLock);
    if (DevCtx->ChannelConnected) {
        handle = DevCtx->ChannelHandle;
        remoteAddr = DevCtx->RemoteAddress;
        DevCtx->ChannelHandle = NULL;
        DevCtx->ChannelConnected = FALSE;
    }
    WdfSpinLockRelease(DevCtx->StateLock);

    if (handle == NULL || DevCtx->ProfileDrvInterface.BthAllocateBrb == NULL) {
        return STATUS_SUCCESS;
    }

    PBRB brb = DevCtx->ProfileDrvInterface.BthAllocateBrb(BRB_L2CA_CLOSE_CHANNEL, 'SDOP');
    if (brb == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    brb->BrbL2caCloseChannel.BtAddress = remoteAddr;
    brb->BrbL2caCloseChannel.ChannelHandle = handle;

    NTSTATUS status = PodStudioSubmitBrbSync(DevCtx, brb);
    DevCtx->ProfileDrvInterface.BthFreeBrb(brb);
    return status;
}

NTSTATUS
PodStudioL2capSend(
    _In_ PPODSTUDIO_DEVICE_CONTEXT DevCtx,
    _In_reads_bytes_(Length) PVOID Buffer,
    _In_ ULONG Length
)
{
    L2CAP_CHANNEL_HANDLE handle;
    BTH_ADDR remoteAddr;

    if (Length == 0 || Length > PODSTUDIO_MAX_PACKET_SIZE) {
        return STATUS_INVALID_PARAMETER;
    }

    WdfSpinLockAcquire(DevCtx->StateLock);
    if (!DevCtx->ChannelConnected || DevCtx->ChannelHandle == NULL) {
        WdfSpinLockRelease(DevCtx->StateLock);
        return STATUS_DEVICE_NOT_CONNECTED;
    }
    handle = DevCtx->ChannelHandle;
    remoteAddr = DevCtx->RemoteAddress;
    WdfSpinLockRelease(DevCtx->StateLock);

    PBRB brb = DevCtx->ProfileDrvInterface.BthAllocateBrb(BRB_L2CA_ACL_TRANSFER, 'SDOP');
    if (brb == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    brb->BrbL2caAclTransfer.BtAddress = remoteAddr;
    brb->BrbL2caAclTransfer.ChannelHandle = handle;
    brb->BrbL2caAclTransfer.TransferFlags = ACL_TRANSFER_DIRECTION_OUT;
    brb->BrbL2caAclTransfer.BufferSize = Length;
    brb->BrbL2caAclTransfer.Buffer = Buffer;
    brb->BrbL2caAclTransfer.BufferMDL = NULL;

    NTSTATUS status = PodStudioSubmitBrbSync(DevCtx, brb);
    if (NT_SUCCESS(status)) {
        WdfSpinLockAcquire(DevCtx->StateLock);
        DevCtx->TotalTxPackets++;
        WdfSpinLockRelease(DevCtx->StateLock);
    }

    DevCtx->ProfileDrvInterface.BthFreeBrb(brb);
    return status;
}

VOID
PodStudioL2capIndicationCallback(
    _In_ PVOID Context,
    _In_ INDICATION_CODE Indication,
    _In_ PINDICATION_PARAMETERS Parameters
)
{
    PPODSTUDIO_DEVICE_CONTEXT devCtx = (PPODSTUDIO_DEVICE_CONTEXT)Context;
    if (devCtx == NULL) {
        return;
    }

    if (Indication == IndicationRemoteDisconnect) {
        WdfSpinLockAcquire(devCtx->StateLock);
        devCtx->ChannelConnected = FALSE;
        devCtx->ChannelHandle = NULL;
        WdfSpinLockRelease(devCtx->StateLock);
        return;
    }

    if (Indication == IndicationRecvPacket && Parameters != NULL) {
        ULONG pktLen = Parameters->Parameters.RecvPacket.PacketLength;
        if (pktLen == 0 || pktLen > PODSTUDIO_MAX_PACKET_SIZE) {
            return;
        }

        // Complete a waiting user-mode IOCTL_PODSTUDIO_RECV_AAP request immediately if present
        WDFREQUEST pendingReq = NULL;
        NTSTATUS qStatus = WdfIoQueueRetrieveNextRequest(devCtx->PendingRecvQueue, &pendingReq);
        if (NT_SUCCESS(qStatus) && pendingReq != NULL) {
            PVOID outBuf = NULL;
            size_t outLen = 0;
            if (NT_SUCCESS(WdfRequestRetrieveOutputBuffer(pendingReq, pktLen, &outBuf, &outLen))) {
                RtlCopyMemory(outBuf, Parameters->Parameters.RecvPacket.Packet, pktLen);
                WdfSpinLockAcquire(devCtx->StateLock);
                devCtx->TotalRxPackets++;
                WdfSpinLockRelease(devCtx->StateLock);
                WdfRequestCompleteWithInformation(pendingReq, STATUS_SUCCESS, pktLen);
                return;
            }
            WdfRequestComplete(pendingReq, STATUS_BUFFER_TOO_SMALL);
        }

        // Otherwise buffer in fixed ring for the next IOCTL_PODSTUDIO_RECV_AAP
        WdfSpinLockAcquire(devCtx->StateLock);
        if (devCtx->RxCount < PODSTUDIO_RX_RING_SLOTS) {
            PPODSTUDIO_RX_SLOT slot = &devCtx->RxRing[devCtx->RxTail];
            slot->Length = pktLen;
            RtlCopyMemory(slot->Data, Parameters->Parameters.RecvPacket.Packet, pktLen);
            devCtx->RxTail = (devCtx->RxTail + 1) % PODSTUDIO_RX_RING_SLOTS;
            devCtx->RxCount++;
            devCtx->TotalRxPackets++;
        }
        WdfSpinLockRelease(devCtx->StateLock);
    }
}
