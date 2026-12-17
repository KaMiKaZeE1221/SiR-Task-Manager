#include "PulseNet.h"
#include <wdmsec.h>

PDEVICE_OBJECT gPulseNetDeviceObject = NULL;
HANDLE gPulseNetEngineHandle = NULL;

static UNICODE_STRING gDosDeviceName;

DRIVER_INITIALIZE DriverEntry;
DRIVER_UNLOAD PulseNetUnload;

static NTSTATUS PulseNetCompleteIrp(PIRP irp, NTSTATUS status, ULONG_PTR information)
{
    irp->IoStatus.Status = status;
    irp->IoStatus.Information = information;
    IoCompleteRequest(irp, IO_NO_INCREMENT);
    return status;
}

static NTSTATUS PulseNetCreateClose(PDEVICE_OBJECT deviceObject, PIRP irp)
{
    UNREFERENCED_PARAMETER(deviceObject);
    return PulseNetCompleteIrp(irp, STATUS_SUCCESS, 0);
}

static NTSTATUS PulseNetDeviceControl(PDEVICE_OBJECT deviceObject, PIRP irp)
{
    PIO_STACK_LOCATION stack;
    PPULSENET_CAPABILITIES output;

    UNREFERENCED_PARAMETER(deviceObject);
    stack = IoGetCurrentIrpStackLocation(irp);

    if (stack->Parameters.DeviceIoControl.IoControlCode != IOCTL_PULSENET_QUERY) {
        return PulseNetCompleteIrp(irp, STATUS_INVALID_DEVICE_REQUEST, 0);
    }

    if (stack->Parameters.DeviceIoControl.OutputBufferLength < sizeof(PULSENET_CAPABILITIES)) {
        return PulseNetCompleteIrp(irp, STATUS_BUFFER_TOO_SMALL, sizeof(PULSENET_CAPABILITIES));
    }

    output = (PPULSENET_CAPABILITIES)irp->AssociatedIrp.SystemBuffer;
    RtlZeroMemory(output, sizeof(*output));
    output->Size = sizeof(*output);
    output->ApiVersion = 1;
    output->DriverVersionMajor = PULSENET_VERSION_MAJOR;
    output->DriverVersionMinor = PULSENET_VERSION_MINOR;
    output->DriverVersionPatch = PULSENET_VERSION_PATCH;
    output->CapabilityFlags = PULSENET_CAP_WFP_CALLOUTS;

    return PulseNetCompleteIrp(irp, STATUS_SUCCESS, sizeof(*output));
}

VOID PulseNetUnload(PDRIVER_OBJECT driverObject)
{
    UNREFERENCED_PARAMETER(driverObject);
    PulseNetWfpUnregister();
    IoDeleteSymbolicLink(&gDosDeviceName);
    if (gPulseNetDeviceObject != NULL) {
        IoDeleteDevice(gPulseNetDeviceObject);
        gPulseNetDeviceObject = NULL;
    }
}

NTSTATUS DriverEntry(PDRIVER_OBJECT driverObject, PUNICODE_STRING registryPath)
{
    NTSTATUS status;
    UNICODE_STRING deviceName;
    UNICODE_STRING sddl;
    ULONG index;

    UNREFERENCED_PARAMETER(registryPath);

    RtlInitUnicodeString(&deviceName, PULSENET_DEVICE_NAME);
    RtlInitUnicodeString(&gDosDeviceName, PULSENET_DOS_DEVICE_NAME);
    RtlInitUnicodeString(&sddl, L"D:P(A;;GA;;;SY)(A;;GA;;;BA)");

    status = IoCreateDeviceSecure(
        driverObject,
        0,
        &deviceName,
        FILE_DEVICE_NETWORK,
        FILE_DEVICE_SECURE_OPEN,
        FALSE,
        &sddl,
        NULL,
        &gPulseNetDeviceObject);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    status = IoCreateSymbolicLink(&gDosDeviceName, &deviceName);
    if (!NT_SUCCESS(status)) {
        IoDeleteDevice(gPulseNetDeviceObject);
        gPulseNetDeviceObject = NULL;
        return status;
    }

    for (index = 0; index <= IRP_MJ_MAXIMUM_FUNCTION; index++) {
        driverObject->MajorFunction[index] = PulseNetCreateClose;
    }
    driverObject->MajorFunction[IRP_MJ_DEVICE_CONTROL] = PulseNetDeviceControl;
    driverObject->DriverUnload = PulseNetUnload;
    gPulseNetDeviceObject->Flags |= DO_BUFFERED_IO;
    gPulseNetDeviceObject->Flags &= ~DO_DEVICE_INITIALIZING;

    status = PulseNetWfpRegister();
    if (!NT_SUCCESS(status)) {
        PulseNetUnload(driverObject);
        return status;
    }

    return STATUS_SUCCESS;
}

