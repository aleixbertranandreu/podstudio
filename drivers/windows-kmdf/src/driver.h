/*++
Module Name:
    driver.h

Abstract:
    PodStudio KMDF Bluetooth L2CAP Profile Driver (Multi-PSM: AAP 0x1001 & ATT 0x001F).
    Shared IOCTL definitions and per-file-object channel contexts matching
    `crates/podstudio-windows/src/kmdf_bridge.rs` byte-for-byte.
--*/

#pragma once

#include <ntddk.h>
#include <wdf.h>
#include <bthdef.h>
#include <bthguid.h>
#include <bthioctl.h>
#include <bthddi.h>

// {8F4B9A21-7C3E-4D1F-A82E-51C0D94A1001}
DEFINE_GUID(GUID_DEVINTERFACE_PODSTUDIO_AAP,
    0x8f4b9a21, 0x7c3e, 0x4d1f, 0xa8, 0x2e, 0x51, 0xc0, 0xd9, 0x4a, 0x10, 0x01);

#define PODSTUDIO_SYMBOLIC_LINK_NAME L"\\DosDevices\\PodStudioAAP"
#define PODSTUDIO_AAP_PSM            0x1001
#define PODSTUDIO_ATT_PSM            0x001F
#define PODSTUDIO_DRIVER_MAJOR       3
#define PODSTUDIO_DRIVER_MINOR       3
#define PODSTUDIO_MAX_PACKET_SIZE    2048
#define PODSTUDIO_RX_RING_SLOTS      32
// Packets the Bluetooth stack keeps while no read is waiting
#define PODSTUDIO_INCOMING_QUEUE     50
#define PODSTUDIO_POOL_TAG           'SDOP'

// Custom IOCTL codes — MUST match crates/podstudio-windows/src/kmdf_bridge.rs
#define FILE_DEVICE_PODSTUDIO            0x8000
#define IOCTL_PODSTUDIO_GET_STATUS       CTL_CODE(FILE_DEVICE_PODSTUDIO, 0x800, METHOD_BUFFERED, FILE_ANY_ACCESS)
#define IOCTL_PODSTUDIO_CONNECT_L2CAP    CTL_CODE(FILE_DEVICE_PODSTUDIO, 0x801, METHOD_BUFFERED, FILE_ANY_ACCESS)
#define IOCTL_PODSTUDIO_DISCONNECT_L2CAP CTL_CODE(FILE_DEVICE_PODSTUDIO, 0x802, METHOD_BUFFERED, FILE_ANY_ACCESS)
#define IOCTL_PODSTUDIO_SEND_AAP         CTL_CODE(FILE_DEVICE_PODSTUDIO, 0x803, METHOD_BUFFERED, FILE_ANY_ACCESS)
#define IOCTL_PODSTUDIO_RECV_AAP         CTL_CODE(FILE_DEVICE_PODSTUDIO, 0x804, METHOD_BUFFERED, FILE_ANY_ACCESS)

#pragma pack(push, 1)
typedef struct _PODSTUDIO_CONNECT_REQUEST {
    UCHAR  BdAddr[6]; // Little-endian 6-byte Bluetooth MAC
    USHORT Psm;       // L2CAP PSM (0x1001 for AAP, 0x001F for ATT)
    USHORT Mtu;       // Preferred inbound MTU (0 = default 2048)
    USHORT Reserved;
} PODSTUDIO_CONNECT_REQUEST, *PPODSTUDIO_CONNECT_REQUEST;

typedef struct _PODSTUDIO_DRIVER_STATUS {
    USHORT DriverVersionMajor;
    USHORT DriverVersionMinor;
    UCHAR  ChannelConnected;
    UCHAR  Reserved[3];
    ULONG  RxPackets;
    ULONG  TxPackets;
} PODSTUDIO_DRIVER_STATUS, *PPODSTUDIO_DRIVER_STATUS;
#pragma pack(pop)

typedef struct _PODSTUDIO_RX_SLOT {
    ULONG Length;
    UCHAR Data[PODSTUDIO_MAX_PACKET_SIZE];
} PODSTUDIO_RX_SLOT, *PPODSTUDIO_RX_SLOT;

typedef struct _PODSTUDIO_DEVICE_CONTEXT {
    WDFDEVICE                     Device;
    WDFIOTARGET                   IoTarget;
    BTH_PROFILE_DRIVER_INTERFACE  ProfileDrvInterface;
    BOOLEAN                       InterfaceReady;
} PODSTUDIO_DEVICE_CONTEXT, *PPODSTUDIO_DEVICE_CONTEXT;

WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(PODSTUDIO_DEVICE_CONTEXT, PodStudioGetDeviceContext)

// Each user-mode handle owns one L2CAP channel, closed with the handle or if the app dies.
//
// Two locks, always taken in this order:
// - ChannelLock (passive): opening, closing and sending. Nothing uses a channel being closed.
// - StateLock (dispatch): the fields that the completion and indication callbacks touch.
//
// ChannelHandle stays set until BRB_L2CA_CLOSE_CHANNEL has been sent, also when the headphones
// hang up first: until then the stack may still call back with this context.
typedef struct _PODSTUDIO_FILE_CONTEXT {
    PPODSTUDIO_DEVICE_CONTEXT     DevCtx;
    L2CAP_CHANNEL_HANDLE          ChannelHandle;
    BTH_ADDR                      RemoteAddress;
    USHORT                        Psm;
    BOOLEAN                       ChannelConnected;
    WDFWAITLOCK                   ChannelLock;
    WDFSPINLOCK                   StateLock;
    WDFQUEUE                      PendingRecvQueue;
    WDFREQUEST                    AsyncReadRequest;
    WDFMEMORY                     AsyncReadBrbMem;
    PBRB                          AsyncReadBrb;
    // Made before opening: closing can't fail for lack of memory, which would leave the stack
    // calling back with a context that's gone
    PBRB                          CloseBrb;
    UCHAR                         AsyncReadBuf[PODSTUDIO_MAX_PACKET_SIZE];
    // Set while no read is in flight: the read uses this context and its BRB until then
    KEVENT                        ReadStopped;
    PODSTUDIO_RX_SLOT             RxRing[PODSTUDIO_RX_RING_SLOTS];
    ULONG                         RxHead;
    ULONG                         RxTail;
    ULONG                         RxCount;
    ULONG                         TotalRxPackets;
    ULONG                         TotalTxPackets;
} PODSTUDIO_FILE_CONTEXT, *PPODSTUDIO_FILE_CONTEXT;

WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(PODSTUDIO_FILE_CONTEXT, PodStudioGetFileContext)

DRIVER_INITIALIZE DriverEntry;
EVT_WDF_DRIVER_DEVICE_ADD PodStudioEvtDeviceAdd;
EVT_WDF_DEVICE_PREPARE_HARDWARE PodStudioEvtDevicePrepareHardware;
EVT_WDF_DEVICE_RELEASE_HARDWARE PodStudioEvtDeviceReleaseHardware;
EVT_WDF_DEVICE_FILE_CREATE PodStudioEvtDeviceFileCreate;
EVT_WDF_FILE_CLEANUP PodStudioEvtFileCleanup;
EVT_WDF_FILE_CLOSE PodStudioEvtFileClose;
EVT_WDF_IO_QUEUE_IO_DEVICE_CONTROL PodStudioEvtIoDeviceControl;

NTSTATUS PodStudioL2capConnect(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx,
    _In_ BTH_ADDR RemoteAddr,
    _In_ USHORT Psm,
    _In_ USHORT Mtu
);

NTSTATUS PodStudioL2capDisconnect(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx
);

NTSTATUS PodStudioL2capSend(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx,
    _In_reads_bytes_(Length) PVOID Buffer,
    _In_ ULONG Length
);

NTSTATUS PodStudioL2capHandleRecv(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx,
    _In_ WDFREQUEST Request
);

VOID PodStudioL2capDeliverRx(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx,
    _In_reads_bytes_(Length) const UCHAR* Data,
    _In_ ULONG Length
);

VOID PodStudioL2capFailPendingRecvs(
    _In_ PPODSTUDIO_FILE_CONTEXT FileCtx,
    _In_ NTSTATUS FailStatus
);

VOID PodStudioL2capIndicationCallback(
    _In_ PVOID Context,
    _In_ INDICATION_CODE Indication,
    _In_ PINDICATION_PARAMETERS Parameters
);
