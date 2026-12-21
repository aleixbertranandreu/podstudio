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
    brb->BrbL2caOpenChannel.CallbackFlags = CALLBACK_DISCONNECT;
    brb->BrbL2caOpenChannel.Callback = PodStudioL2capIndicationCallback;
    brb->BrbL2caOpenChannel.CallbackContext = DevCtx;
    brb->BrbL2caOpenChannel.ReferenceObject = WdfDeviceWdmGetDeviceObject(DevCtx->Device);

    status = PodStudioSubmitBrbSync(DevCtx, brb, 5);
    if (NT_SUCCESS(status)) {
        WdfSpinLockAcquire(DevCtx->StateLock);
        DevCtx->ChannelHandle = brb->BrbL2caOpenChannel.ChannelHandle;
        DevCtx->RemoteAddress = RemoteAddr;
        DevCtx->ChannelConnected = TRUE;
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

    NTSTATUS status = PodStudioSubmitBrbSync(DevCtx, brb, 3);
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

    NTSTATUS status = PodStudioSubmitBrbSync(DevCtx, brb, 4);
    if (NT_SUCCESS(status)) {
        WdfSpinLockAcquire(DevCtx->StateLock);
        DevCtx->TotalTxPackets++;
        WdfSpinLockRelease(DevCtx->StateLock);
    }

    DevCtx->ProfileDrvInterface.BthFreeBrb(brb);
    return status;
}

NTSTATUS
PodStudioL2capRecv(
    _In_ PPODSTUDIO_DEVICE_CONTEXT DevCtx,
    _Out_writes_bytes_to_(Length, *BytesRead) PVOID Buffer,
    _In_ ULONG Length,
    _Out_ PULONG BytesRead
)
{
    L2CAP_CHANNEL_HANDLE handle;
    BTH_ADDR remoteAddr;

    *BytesRead = 0;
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
    brb->BrbL2caAclTransfer.TransferFlags = ACL_TRANSFER_DIRECTION_IN | ACL_SHORT_TRANSFER_OK;
    brb->BrbL2caAclTransfer.BufferSize = Length;
    brb->BrbL2caAclTransfer.Buffer = Buffer;
    brb->BrbL2caAclTransfer.BufferMDL = NULL;

    NTSTATUS status = PodStudioSubmitBrbSync(DevCtx, brb, 2);
    if (NT_SUCCESS(status)) {
        *BytesRead = brb->BrbL2caAclTransfer.BufferSize;
        WdfSpinLockAcquire(DevCtx->StateLock);
        DevCtx->TotalRxPackets++;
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
    UNREFERENCED_PARAMETER(Parameters);

    PPODSTUDIO_DEVICE_CONTEXT devCtx = (PPODSTUDIO_DEVICE_CONTEXT)Context;
    if (devCtx == NULL) {
        return;
    }

    if (Indication == IndicationRemoteDisconnect) {
        WdfSpinLockAcquire(devCtx->StateLock);
        devCtx->ChannelConnected = FALSE;
        devCtx->ChannelHandle = NULL;
        WdfSpinLockRelease(devCtx->StateLock);
    }
}
