/*++
Module Name:
    ioctl.c

Abstract:
    User-mode overlapped DeviceIoControl dispatcher bridging `podstudio-windows`
    to per-handle L2CAP channels (AAP PSM 0x1001 & ATT PSM 0x001F).
--*/

#include "driver.h"

static BTH_ADDR
PodStudioParseBthAddr(_In_reads_bytes_(6) const UCHAR BdAddr[6])
{
    BTH_ADDR addr = 0;
    for (int i = 5; i >= 0; --i) {
        addr = (addr << 8) | BdAddr[i];
    }
    return addr;
}

VOID
PodStudioEvtIoDeviceControl(
    _In_ WDFQUEUE   Queue,
    _In_ WDFREQUEST Request,
    _In_ size_t     OutputBufferLength,
    _In_ size_t     InputBufferLength,
    _In_ ULONG      IoControlCode
)
{
    UNREFERENCED_PARAMETER(Queue);
    UNREFERENCED_PARAMETER(OutputBufferLength);

    WDFFILEOBJECT fileObj = WdfRequestGetFileObject(Request);
    if (fileObj == NULL) {
        WdfRequestComplete(Request, STATUS_INVALID_HANDLE);
        return;
    }

    PPODSTUDIO_FILE_CONTEXT fileCtx = PodStudioGetFileContext(fileObj);
    NTSTATUS status = STATUS_INVALID_DEVICE_REQUEST;
    ULONG_PTR info = 0;

    switch (IoControlCode) {
    case IOCTL_PODSTUDIO_GET_STATUS: {
        PPODSTUDIO_DRIVER_STATUS outStatus = NULL;
        status = WdfRequestRetrieveOutputBuffer(
            Request,
            sizeof(PODSTUDIO_DRIVER_STATUS),
            (PVOID*)&outStatus,
            NULL
        );
        if (NT_SUCCESS(status)) {
            RtlZeroMemory(outStatus, sizeof(*outStatus));
            WdfSpinLockAcquire(fileCtx->StateLock);
            outStatus->DriverVersionMajor = PODSTUDIO_DRIVER_MAJOR;
            outStatus->DriverVersionMinor = PODSTUDIO_DRIVER_MINOR;
            outStatus->ChannelConnected = fileCtx->ChannelConnected ? 1 : 0;
            outStatus->RxPackets = fileCtx->TotalRxPackets;
            outStatus->TxPackets = fileCtx->TotalTxPackets;
            WdfSpinLockRelease(fileCtx->StateLock);
            info = sizeof(PODSTUDIO_DRIVER_STATUS);
        }
        break;
    }

    case IOCTL_PODSTUDIO_CONNECT_L2CAP: {
        PPODSTUDIO_CONNECT_REQUEST reqBuf = NULL;
        status = WdfRequestRetrieveInputBuffer(
            Request,
            sizeof(PODSTUDIO_CONNECT_REQUEST),
            (PVOID*)&reqBuf,
            NULL
        );
        if (NT_SUCCESS(status)) {
            BTH_ADDR addr = PodStudioParseBthAddr(reqBuf->BdAddr);
            status = PodStudioL2capConnect(fileCtx, addr, reqBuf->Psm, reqBuf->Mtu);
        }
        break;
    }

    case IOCTL_PODSTUDIO_DISCONNECT_L2CAP: {
        status = PodStudioL2capDisconnect(fileCtx);
        break;
    }

    case IOCTL_PODSTUDIO_SEND_AAP: {
        PVOID inBuf = NULL;
        size_t inLen = 0;
        if (InputBufferLength == 0 || InputBufferLength > PODSTUDIO_MAX_PACKET_SIZE) {
            status = STATUS_INVALID_BUFFER_SIZE;
            break;
        }
        status = WdfRequestRetrieveInputBuffer(Request, 1, &inBuf, &inLen);
        if (NT_SUCCESS(status)) {
            status = PodStudioL2capSend(fileCtx, inBuf, (ULONG)inLen);
            if (NT_SUCCESS(status)) {
                info = inLen;
            }
        }
        break;
    }

    case IOCTL_PODSTUDIO_RECV_AAP: {
        // Completes immediately from RxRing or pends in PendingRecvQueue (returns STATUS_PENDING)
        status = PodStudioL2capHandleRecv(fileCtx, Request);
        if (status == STATUS_PENDING) {
            return;
        }
        // Completed inside PodStudioL2capHandleRecv when STATUS_SUCCESS or error
        return;
    }

    default:
        status = STATUS_INVALID_DEVICE_REQUEST;
        break;
    }

    WdfRequestCompleteWithInformation(Request, status, info);
}
