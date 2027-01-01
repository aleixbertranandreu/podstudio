/*++
Module Name:
    driver.c

Abstract:
    KMDF DriverEntry, PnP hardware setup, Bluetooth Profile Driver interface query,
    per-device interface (`GUID_DEVINTERFACE_PODSTUDIO_AAP`), and per-file-object
    L2CAP channel lifecycle management.
--*/

#include <initguid.h>
#include "driver.h"

#ifdef ALLOC_PRAGMA
#pragma alloc_text(INIT, DriverEntry)
#pragma alloc_text(PAGE, PodStudioEvtDeviceAdd)
#pragma alloc_text(PAGE, PodStudioEvtDevicePrepareHardware)
#pragma alloc_text(PAGE, PodStudioEvtDeviceReleaseHardware)
#pragma alloc_text(PAGE, PodStudioEvtDeviceFileCreate)
#pragma alloc_text(PAGE, PodStudioEvtFileCleanup)
#pragma alloc_text(PAGE, PodStudioEvtFileClose)
#endif

NTSTATUS
DriverEntry(
    _In_ PDRIVER_OBJECT  DriverObject,
    _In_ PUNICODE_STRING RegistryPath
)
{
    WDF_DRIVER_CONFIG config;

    WDF_DRIVER_CONFIG_INIT(&config, PodStudioEvtDeviceAdd);
    return WdfDriverCreate(
        DriverObject,
        RegistryPath,
        WDF_NO_OBJECT_ATTRIBUTES,
        &config,
        WDF_NO_HANDLE
    );
}

NTSTATUS
PodStudioEvtDeviceAdd(
    _In_    WDFDRIVER       Driver,
    _Inout_ PWDFDEVICE_INIT DeviceInit
)
{
    UNREFERENCED_PARAMETER(Driver);
    PAGED_CODE();

    NTSTATUS status;
    WDFDEVICE device;
    WDF_OBJECT_ATTRIBUTES attributes;
    WDF_OBJECT_ATTRIBUTES fileAttrs;
    WDF_OBJECT_ATTRIBUTES queueAttrs;
    WDF_FILEOBJECT_CONFIG fileConfig;
    WDF_PNPPOWER_EVENT_CALLBACKS pnpCallbacks;
    WDF_IO_QUEUE_CONFIG queueConfig;
    PPODSTUDIO_DEVICE_CONTEXT devCtx;
    DECLARE_CONST_UNICODE_STRING(symLink, PODSTUDIO_SYMBOLIC_LINK_NAME);

    WDF_PNPPOWER_EVENT_CALLBACKS_INIT(&pnpCallbacks);
    pnpCallbacks.EvtDevicePrepareHardware = PodStudioEvtDevicePrepareHardware;
    pnpCallbacks.EvtDeviceReleaseHardware = PodStudioEvtDeviceReleaseHardware;
    WdfDeviceInitSetPnpPowerEventCallbacks(DeviceInit, &pnpCallbacks);

    WDF_FILEOBJECT_CONFIG_INIT(
        &fileConfig,
        PodStudioEvtDeviceFileCreate,
        PodStudioEvtFileClose,
        PodStudioEvtFileCleanup
    );
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&fileAttrs, PODSTUDIO_FILE_CONTEXT);
    WdfDeviceInitSetFileObjectConfig(DeviceInit, &fileConfig, &fileAttrs);

    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attributes, PODSTUDIO_DEVICE_CONTEXT);
    status = WdfDeviceCreate(&DeviceInit, &attributes, &device);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    devCtx = PodStudioGetDeviceContext(device);
    RtlZeroMemory(devCtx, sizeof(*devCtx));
    devCtx->Device = device;
    devCtx->IoTarget = WdfDeviceGetIoTarget(device);

    // Parallel IOCTL queue so overlapped SEND and RECV never serialize or deadlock
    WDF_IO_QUEUE_CONFIG_INIT_DEFAULT_QUEUE(&queueConfig, WdfIoQueueDispatchParallel);
    queueConfig.EvtIoDeviceControl = PodStudioEvtIoDeviceControl;
    // The handlers wait for the Bluetooth stack, which is only allowed at PASSIVE_LEVEL
    WDF_OBJECT_ATTRIBUTES_INIT(&queueAttrs);
    queueAttrs.ExecutionLevel = WdfExecutionLevelPassive;
    status = WdfIoQueueCreate(device, &queueConfig, &queueAttrs, WDF_NO_HANDLE);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    // Per-device PnP interface (safe when multiple AirPods/Beats are paired)
    status = WdfDeviceCreateDeviceInterface(
        device,
        &GUID_DEVINTERFACE_PODSTUDIO_AAP,
        NULL
    );
    if (!NT_SUCCESS(status)) {
        return status;
    }

    // Best-effort legacy symbolic link; ignore collision if a second paired device attaches
    NTSTATUS symStatus = WdfDeviceCreateSymbolicLink(device, &symLink);
    if (!NT_SUCCESS(symStatus) && symStatus != STATUS_OBJECT_NAME_COLLISION) {
        return symStatus;
    }

    return STATUS_SUCCESS;
}

NTSTATUS
PodStudioEvtDevicePrepareHardware(
    _In_ WDFDEVICE    Device,
    _In_ WDFCMRESLIST ResourcesRaw,
    _In_ WDFCMRESLIST ResourcesTranslated
)
{
    UNREFERENCED_PARAMETER(ResourcesRaw);
    UNREFERENCED_PARAMETER(ResourcesTranslated);
    PAGED_CODE();

    PPODSTUDIO_DEVICE_CONTEXT devCtx = PodStudioGetDeviceContext(Device);
    NTSTATUS status = WdfFdoQueryForInterface(
        Device,
        &GUID_BTHDDI_PROFILE_DRIVER_INTERFACE,
        (PINTERFACE)&devCtx->ProfileDrvInterface,
        sizeof(BTH_PROFILE_DRIVER_INTERFACE),
        BTHDDI_PROFILE_DRIVER_INTERFACE_VERSION_FOR_QI,
        NULL
    );
    if (NT_SUCCESS(status)) {
        devCtx->InterfaceReady = TRUE;
    }
    return status;
}

NTSTATUS
PodStudioEvtDeviceReleaseHardware(
    _In_ WDFDEVICE    Device,
    _In_ WDFCMRESLIST ResourcesTranslated
)
{
    UNREFERENCED_PARAMETER(ResourcesTranslated);
    PAGED_CODE();

    PPODSTUDIO_DEVICE_CONTEXT devCtx = PodStudioGetDeviceContext(Device);
    devCtx->InterfaceReady = FALSE;
    return STATUS_SUCCESS;
}

VOID
PodStudioEvtDeviceFileCreate(
    _In_ WDFDEVICE     Device,
    _In_ WDFREQUEST    Request,
    _In_ WDFFILEOBJECT FileObject
)
{
    PAGED_CODE();

    NTSTATUS status;
    PPODSTUDIO_DEVICE_CONTEXT devCtx = PodStudioGetDeviceContext(Device);
    PPODSTUDIO_FILE_CONTEXT fileCtx = PodStudioGetFileContext(FileObject);
    WDF_OBJECT_ATTRIBUTES attrs;
    WDF_IO_QUEUE_CONFIG queueConfig;

    RtlZeroMemory(fileCtx, sizeof(*fileCtx));
    fileCtx->DevCtx = devCtx;
    KeInitializeEvent(&fileCtx->ReadStopped, NotificationEvent, TRUE);

    WDF_OBJECT_ATTRIBUTES_INIT(&attrs);
    attrs.ParentObject = FileObject;
    status = WdfWaitLockCreate(&attrs, &fileCtx->ChannelLock);
    if (!NT_SUCCESS(status)) {
        WdfRequestComplete(Request, status);
        return;
    }

    WDF_OBJECT_ATTRIBUTES_INIT(&attrs);
    attrs.ParentObject = FileObject;
    status = WdfSpinLockCreate(&attrs, &fileCtx->StateLock);
    if (!NT_SUCCESS(status)) {
        WdfRequestComplete(Request, status);
        return;
    }

    // Per-handle manual queue holding pending overlapped IOCTL_PODSTUDIO_RECV_AAP reads
    WDF_IO_QUEUE_CONFIG_INIT(&queueConfig, WdfIoQueueDispatchManual);
    WDF_OBJECT_ATTRIBUTES_INIT(&attrs);
    attrs.ParentObject = FileObject;
    status = WdfIoQueueCreate(
        Device,
        &queueConfig,
        &attrs,
        &fileCtx->PendingRecvQueue
    );
    if (!NT_SUCCESS(status)) {
        WdfRequestComplete(Request, status);
        return;
    }

    WdfRequestComplete(Request, STATUS_SUCCESS);
}

// The app closed its last handle, or it ended: hang up now.
VOID
PodStudioEvtFileCleanup(
    _In_ WDFFILEOBJECT FileObject
)
{
    PAGED_CODE();
    (VOID)PodStudioL2capDisconnect(PodStudioGetFileContext(FileObject));
}

// No request is left. This only finds something if one opened a channel during cleanup.
VOID
PodStudioEvtFileClose(
    _In_ WDFFILEOBJECT FileObject
)
{
    PAGED_CODE();
    (VOID)PodStudioL2capDisconnect(PodStudioGetFileContext(FileObject));
}
