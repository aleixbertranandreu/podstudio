/*++
Module Name:
    ioctl.c

Abstract:
    User-mode DeviceIoControl dispatcher bridging `podstudio-windows` to L2CAP PSM 0x1001.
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
    WDFDEVICE device = WdfIoQueueGetDevice(Queue);
    PPODSTUDIO_DEVICE_CONTEXT devCtx = PodStudioGetDeviceContext(device);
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
            WdfSpinLockAcquire(devCtx->StateLock);
            outStatus->DriverVersionMajor = PODSTUDIO_DRIVER_MAJOR;
            outStatus->DriverVersionMinor = PODSTUDIO_DRIVER_MINOR;
            outStatus->ChannelConnected = devCtx->ChannelConnected ? 1 : 0;
            outStatus->RxPackets = devCtx->TotalRxPackets;
            outStatus->TxPackets = devCtx->TotalTxPackets;
            WdfSpinLockRelease(devCtx->StateLock);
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
            status = PodStudioL2capConnect(devCtx, addr, reqBuf->Psm);
        }
        break;
    }

    case IOCTL_PODSTUDIO_DISCONNECT_L2CAP: {
        status = PodStudioL2capDisconnect(devCtx);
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
            status = PodStudioL2capSend(devCtx, inBuf, (ULONG)inLen);
            if (NT_SUCCESS(status)) {
                info = inLen;
            }
        }
        break;
    }

    case IOCTL_PODSTUDIO_RECV_AAP: {
        PVOID outBuf = NULL;
        size_t outLen = 0;
        status = WdfRequestRetrieveOutputBuffer(Request, 1, &outBuf, &outLen);
        if (!NT_SUCCESS(status)) {
            break;
        }

        WdfSpinLockAcquire(devCtx->StateLock);
        if (devCtx->RxCount > 0) {
            PPODSTUDIO_RX_SLOT slot = &devCtx->RxRing[devCtx->RxHead];
            if (outLen < slot->Length) {
                WdfSpinLockRelease(devCtx->StateLock);
                status = STATUS_BUFFER_TOO_SMALL;
                break;
            }
            ULONG copyLen = slot->Length;
            RtlCopyMemory(outBuf, slot->Data, copyLen);
            devCtx->RxHead = (devCtx->RxHead + 1) % PODSTUDIO_RX_RING_SLOTS;
            devCtx->RxCount--;
            WdfSpinLockRelease(devCtx->StateLock);
            info = copyLen;
            status = STATUS_SUCCESS;
            break;
        }
        WdfSpinLockRelease(devCtx->StateLock);

        // No queued packet yet: park request asynchronously until L2CAP IndicationRecvPacket
        status = WdfRequestForwardToIoQueue(Request, devCtx->PendingRecvQueue);
        if (NT_SUCCESS(status)) {
            return; // Completed asynchronously
        }
        break;
    }

    default:
        UNREFERENCED_PARAMETER(OutputBufferLength);
        status = STATUS_INVALID_DEVICE_REQUEST;
        break;
    }

    WdfRequestCompleteWithInformation(Request, status, info);
}
