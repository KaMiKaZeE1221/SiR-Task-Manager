#pragma once

#include <ntddk.h>
#include <fwpsk.h>
#include <fwpmk.h>

#define PULSENET_DEVICE_NAME L"\\Device\\PulseNet"
#define PULSENET_DOS_DEVICE_NAME L"\\DosDevices\\PulseNet"
#define PULSENET_VERSION_MAJOR 0
#define PULSENET_VERSION_MINOR 9
#define PULSENET_VERSION_PATCH 0

#define IOCTL_PULSENET_QUERY CTL_CODE(FILE_DEVICE_NETWORK, 0x900, METHOD_BUFFERED, FILE_READ_ACCESS)

#define PULSENET_CAP_WFP_CALLOUTS 0x00000001UL

typedef struct _PULSENET_CAPABILITIES {
    ULONG Size;
    ULONG ApiVersion;
    ULONG DriverVersionMajor;
    ULONG DriverVersionMinor;
    ULONG DriverVersionPatch;
    ULONG CapabilityFlags;
} PULSENET_CAPABILITIES, *PPULSENET_CAPABILITIES;

extern PDEVICE_OBJECT gPulseNetDeviceObject;
extern HANDLE gPulseNetEngineHandle;

NTSTATUS PulseNetWfpRegister(VOID);
VOID PulseNetWfpUnregister(VOID);

