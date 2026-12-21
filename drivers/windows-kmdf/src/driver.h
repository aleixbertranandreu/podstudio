/*++
Module Name:
    driver.h

Abstract:
    PodStudio KMDF Bluetooth L2CAP Profile Driver (PSM 0x1001 / Apple AAP).
    Shared IOCTL definitions and device context structs matching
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
#define PODSTUDIO_DRIVER_MAJOR       2
#define PODSTUDIO_DRIVER_MINOR       0
#define PODSTUDIO_MAX_PACKET_SIZE    2048
#define PODSTUDIO_RX_RING_SLOTS      32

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
    USHORT Psm;       // L2CAP PSM (0x1001)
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
    L2CAP_CHANNEL_HANDLE          ChannelHandle;
    BTH_ADDR                      RemoteAddress;
    BOOLEAN                       ChannelConnected;
    WDFSPINLOCK                   StateLock;
    WDFQUEUE                      PendingRecvQueue;
    PODSTUDIO_RX_SLOT             RxRing[PODSTUDIO_RX_RING_SLOTS];
    ULONG                         RxHead;
    ULONG                         RxTail;
    ULONG                         RxCount;
    ULONG                         TotalRxPackets;
    ULONG                         TotalTxPackets;
} PODSTUDIO_DEVICE_CONTEXT, *PPODSTUDIO_DEVICE_CONTEXT;

WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(PODSTUDIO_DEVICE_CONTEXT, PodStudioGetDeviceContext)

DRIVER_INITIALIZE DriverEntry;
EVT_WDF_DRIVER_DEVICE_ADD PodStudioEvtDeviceAdd;
EVT_WDF_DEVICE_PREPARE_HARDWARE PodStudioEvtDevicePrepareHardware;
EVT_WDF_DEVICE_RELEASE_HARDWARE PodStudioEvtDeviceReleaseHardware;
EVT_WDF_IO_QUEUE_IO_DEVICE_CONTROL PodStudioEvtIoDeviceControl;

NTSTATUS PodStudioL2capConnect(
    _In_ PPODSTUDIO_DEVICE_CONTEXT DevCtx,
    _In_ BTH_ADDR RemoteAddr,
    _In_ USHORT Psm
);

NTSTATUS PodStudioL2capDisconnect(
    _In_ PPODSTUDIO_DEVICE_CONTEXT DevCtx
);

NTSTATUS PodStudioL2capSend(
    _In_ PPODSTUDIO_DEVICE_CONTEXT DevCtx,
    _In_reads_bytes_(Length) PVOID Buffer,
    _In_ ULONG Length
);

NTSTATUS PodStudioL2capRecv(
    _In_ PPODSTUDIO_DEVICE_CONTEXT DevCtx,
    _Out_writes_bytes_to_(Length, *BytesRead) PVOID Buffer,
    _In_ ULONG Length,
    _Out_ PULONG BytesRead
);

VOID PodStudioL2capIndicationCallback(
    _In_ PVOID Context,
    _In_ INDICATION_CODE Indication,
    _In_ PINDICATION_PARAMETERS Parameters
);
