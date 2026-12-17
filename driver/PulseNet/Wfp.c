#include "PulseNet.h"

// Stable product GUIDs. Do not regenerate these after a release: WFP uses them
// to identify Pulse's provider, sublayer, callouts, and filters.
static const GUID PULSENET_PROVIDER_KEY =
    {0x6b103b95,0xb5ef,0x46a9,{0xb2,0x72,0x0c,0x20,0xa0,0xe1,0xc5,0x63}};
static const GUID PULSENET_SUBLAYER_KEY =
    {0xec2ab1d0,0x841b,0x474a,{0x99,0xd0,0xac,0xed,0xe1,0x62,0x1c,0x70}};
static const GUID PULSENET_CONNECT_V4_KEY =
    {0xa4be5b27,0x4591,0x4a79,{0xa6,0x58,0x16,0x8b,0x7b,0xc9,0xbb,0x4e}};
static const GUID PULSENET_CONNECT_V6_KEY =
    {0x1a8cff69,0x361d,0x4912,{0x9d,0xf0,0x5a,0x75,0xaa,0xd5,0x44,0x10}};

static UINT32 gConnectV4CalloutId;
static UINT32 gConnectV6CalloutId;

static VOID NTAPI PulseNetClassify(
    const FWPS_INCOMING_VALUES0 *inFixedValues,
    const FWPS_INCOMING_METADATA_VALUES0 *inMetaValues,
    VOID *layerData,
    const FWPS_FILTER0 *filter,
    UINT64 flowContext,
    FWPS_CLASSIFY_OUT0 *classifyOut)
{
    UNREFERENCED_PARAMETER(inFixedValues);
    UNREFERENCED_PARAMETER(inMetaValues);
    UNREFERENCED_PARAMETER(layerData);
    UNREFERENCED_PARAMETER(filter);
    UNREFERENCED_PARAMETER(flowContext);

    // Version 0.9.0 registers the production WFP plumbing but intentionally
    // observes only. Enforcement is never enabled until its policy channel and
    // packet-shaping path have completed verifier and signing validation.
    if ((classifyOut->rights & FWPS_RIGHT_ACTION_WRITE) != 0) {
        classifyOut->actionType = FWP_ACTION_CONTINUE;
    }
}

static NTSTATUS NTAPI PulseNetNotify(
    FWPS_CALLOUT_NOTIFY_TYPE notifyType,
    const GUID *filterKey,
    const FWPS_FILTER0 *filter)
{
    UNREFERENCED_PARAMETER(notifyType);
    UNREFERENCED_PARAMETER(filterKey);
    UNREFERENCED_PARAMETER(filter);
    return STATUS_SUCCESS;
}

static NTSTATUS PulseNetRegisterRuntimeCallout(const GUID *key, UINT32 *calloutId)
{
    FWPS_CALLOUT0 callout;
    RtlZeroMemory(&callout, sizeof(callout));
    callout.calloutKey = *key;
    callout.classifyFn = PulseNetClassify;
    callout.notifyFn = PulseNetNotify;
    return FwpsCalloutRegister0(gPulseNetDeviceObject, &callout, calloutId);
}

static NTSTATUS PulseNetAddEngineCalloutAndFilter(
    const GUID *calloutKey,
    const GUID *layerKey,
    PCWSTR name)
{
    FWPM_CALLOUT0 callout;
    FWPM_FILTER0 filter;
    NTSTATUS status;

    RtlZeroMemory(&callout, sizeof(callout));
    callout.calloutKey = *calloutKey;
    callout.displayData.name = (PWSTR)name;
    callout.displayData.description = L"Pulse Network Control inspection callout";
    callout.providerKey = (GUID *)&PULSENET_PROVIDER_KEY;
    callout.applicableLayer = *layerKey;
    status = FwpmCalloutAdd0(gPulseNetEngineHandle, &callout, NULL, NULL);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    RtlZeroMemory(&filter, sizeof(filter));
    filter.displayData.name = (PWSTR)name;
    filter.displayData.description = L"Pulse Network Control inspection filter";
    filter.providerKey = (GUID *)&PULSENET_PROVIDER_KEY;
    filter.layerKey = *layerKey;
    filter.subLayerKey = PULSENET_SUBLAYER_KEY;
    filter.action.type = FWP_ACTION_CALLOUT_INSPECTION;
    filter.action.calloutKey = *calloutKey;
    filter.weight.type = FWP_EMPTY;
    return FwpmFilterAdd0(gPulseNetEngineHandle, &filter, NULL, NULL);
}

NTSTATUS PulseNetWfpRegister(VOID)
{
    FWPM_SESSION0 session;
    FWPM_PROVIDER0 provider;
    FWPM_SUBLAYER0 subLayer;
    NTSTATUS status;
    BOOLEAN transactionStarted = FALSE;

    status = PulseNetRegisterRuntimeCallout(&PULSENET_CONNECT_V4_KEY, &gConnectV4CalloutId);
    if (!NT_SUCCESS(status)) goto Exit;
    status = PulseNetRegisterRuntimeCallout(&PULSENET_CONNECT_V6_KEY, &gConnectV6CalloutId);
    if (!NT_SUCCESS(status)) goto Exit;

    RtlZeroMemory(&session, sizeof(session));
    session.displayData.name = L"Pulse Network Control dynamic session";
    session.flags = FWPM_SESSION_FLAG_DYNAMIC;
    status = FwpmEngineOpen0(NULL, RPC_C_AUTHN_WINNT, NULL, &session, &gPulseNetEngineHandle);
    if (!NT_SUCCESS(status)) goto Exit;

    status = FwpmTransactionBegin0(gPulseNetEngineHandle, 0);
    if (!NT_SUCCESS(status)) goto Exit;
    transactionStarted = TRUE;

    RtlZeroMemory(&provider, sizeof(provider));
    provider.providerKey = PULSENET_PROVIDER_KEY;
    provider.displayData.name = L"Pulse Network Control";
    provider.displayData.description = L"Pulse application network-control provider";
    status = FwpmProviderAdd0(gPulseNetEngineHandle, &provider, NULL);
    if (!NT_SUCCESS(status) && status != STATUS_FWP_ALREADY_EXISTS) goto Exit;

    RtlZeroMemory(&subLayer, sizeof(subLayer));
    subLayer.subLayerKey = PULSENET_SUBLAYER_KEY;
    subLayer.displayData.name = L"Pulse Network Control";
    subLayer.displayData.description = L"Pulse application network-control sublayer";
    subLayer.providerKey = (GUID *)&PULSENET_PROVIDER_KEY;
    subLayer.weight = 0x5000;
    status = FwpmSubLayerAdd0(gPulseNetEngineHandle, &subLayer, NULL);
    if (!NT_SUCCESS(status) && status != STATUS_FWP_ALREADY_EXISTS) goto Exit;

    status = PulseNetAddEngineCalloutAndFilter(
        &PULSENET_CONNECT_V4_KEY,
        &FWPM_LAYER_ALE_AUTH_CONNECT_V4,
        L"Pulse outbound connection inspection (IPv4)");
    if (!NT_SUCCESS(status)) goto Exit;
    status = PulseNetAddEngineCalloutAndFilter(
        &PULSENET_CONNECT_V6_KEY,
        &FWPM_LAYER_ALE_AUTH_CONNECT_V6,
        L"Pulse outbound connection inspection (IPv6)");
    if (!NT_SUCCESS(status)) goto Exit;

    status = FwpmTransactionCommit0(gPulseNetEngineHandle);
    transactionStarted = FALSE;

Exit:
    if (!NT_SUCCESS(status)) {
        if (transactionStarted) FwpmTransactionAbort0(gPulseNetEngineHandle);
        PulseNetWfpUnregister();
    }
    return status;
}

VOID PulseNetWfpUnregister(VOID)
{
    if (gPulseNetEngineHandle != NULL) {
        FwpmEngineClose0(gPulseNetEngineHandle);
        gPulseNetEngineHandle = NULL;
    }
    if (gConnectV6CalloutId != 0) {
        FwpsCalloutUnregisterById0(gConnectV6CalloutId);
        gConnectV6CalloutId = 0;
    }
    if (gConnectV4CalloutId != 0) {
        FwpsCalloutUnregisterById0(gConnectV4CalloutId);
        gConnectV4CalloutId = 0;
    }
}

