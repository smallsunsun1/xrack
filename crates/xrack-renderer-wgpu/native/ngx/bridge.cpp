// Optional NGX bridge. The SDK and vendor runtime stay outside XRack.
#if defined(_WIN32)
#define WIN32_LEAN_AND_MEAN
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#endif
#ifndef XRACK_NGX_ID
#include "xrack_ngx_project.h"
#endif
#include <vulkan/vulkan.h>
#include <nvsdk_ngx_helpers_vk.h>
#if __has_include(<nvsdk_ngx_helpers_dlssd_vk.h>)
#include <nvsdk_ngx_helpers_dlssd_vk.h>
#define XRACK_HAS_RR 1
#endif
#include <cstdint>
#include <mutex>
#include <cstdio>
#include <cstring>
#include <cstdlib>

#ifdef _WIN32
#define XR_EXPORT extern "C" __declspec(dllexport)
#else
#define XR_EXPORT extern "C" __attribute__((visibility("default")))
#endif

namespace {
struct Extensions {
    const char* const* instance;
    const char* const* device;
    uint32_t instance_count, device_count;
};

bool supports(const char* const* enabled,uint32_t count,const VkExtensionProperties* needed,uint32_t n) {
    if (n && !needed) return false;
    for (uint32_t i=0;i<n;i++) {
        uint32_t j=0;
        while (j<count && std::strcmp(needed[i].extensionName,enabled[j])) ++j;
        if (j==count) {
            std::fprintf(stderr,"XRack NGX missing Vulkan extension %s\n", needed[i].extensionName);
            return false;
        }
    }
    return true;
}

bool requirements(VkInstance instance,VkPhysicalDevice physical,const wchar_t* directory,const Extensions& extensions,
                  NVSDK_NGX_Feature feature = NVSDK_NGX_Feature_SuperSampling) {
    NVSDK_NGX_FeatureDiscoveryInfo info{};
    info.SDKVersion=NVSDK_NGX_Version_API;
    info.FeatureID=feature;
    info.Identifier.IdentifierType=NVSDK_NGX_Application_Identifier_Type_Project_Id;
    info.Identifier.v.ProjectDesc={XRACK_NGX_ID,NVSDK_NGX_ENGINE_TYPE_CUSTOM,"XRack"};
    info.ApplicationDataPath=directory;
    NVSDK_NGX_FeatureRequirement requirement{};
    if (NVSDK_NGX_FAILED(NVSDK_NGX_VULKAN_GetFeatureRequirements(instance,physical,&info,&requirement))
        || requirement.FeatureSupported!=0) return false;
    uint32_t count=0;
    VkExtensionProperties* required=nullptr;
    if (NVSDK_NGX_FAILED(NVSDK_NGX_VULKAN_GetFeatureInstanceExtensionRequirements(&info,&count,&required))
        || !supports(extensions.instance,extensions.instance_count,required,count)) return false;
    return NVSDK_NGX_SUCCEED(NVSDK_NGX_VULKAN_GetFeatureDeviceExtensionRequirements(
        instance,physical,&info,&count,&required)) && supports(extensions.device,extensions.device_count,required,count);
}

struct Image {
    VkImage image;
    VkImageView view;
};
struct Frame {
    VkCommandBuffer command;
    Image color, depth, motion, output;
    uint32_t width, height, out_width, out_height;
    float jitter_x, jitter_y;
    uint32_t reset, reverse;
};
static_assert(sizeof(Frame) == 104);
struct Context {
    VkDevice device;
    NVSDK_NGX_Parameter* parameters;
    NVSDK_NGX_Handle* feature;
    NVSDK_NGX_PerfQuality_Value profile;
#ifdef XRACK_HAS_RR
    NVSDK_NGX_Handle* rr;
    NVSDK_NGX_Parameter* rr_params;
#endif
    uint32_t width, height, out_width, out_height, reverse;
};
#ifdef _WIN32
// Match the NGX CRT without pulling the LLVM toolchain's C++ threading
// runtime (which has a different Windows wide-stdio ABI) into the DLL.
struct Gate {
    SRWLOCK value = SRWLOCK_INIT;
    void lock() { AcquireSRWLockExclusive(&value); }
    void unlock() { ReleaseSRWLockExclusive(&value); }
};
#else
using Gate = std::mutex;
#endif
Gate gate;
// The title warmup renderer may share a device with the window. Initialize
// NGX once, but give each renderer its own parameter map and feature history.
VkDevice active_device = VK_NULL_HANDLE;
size_t clients = 0;

bool initialize(VkInstance instance, VkPhysicalDevice physical, VkDevice device,
                const wchar_t* data_dir) {
#ifdef _WIN32
    // Use the loader that owns the live wgpu instance. Do not search the
    // current working directory or require a system Vulkan SDK at build time.
    auto loader = GetModuleHandleW(L"vulkan-1.dll");
    auto getInstance = loader ? reinterpret_cast<PFN_vkGetInstanceProcAddr>(
        GetProcAddress(loader, "vkGetInstanceProcAddr")) : nullptr;
    auto getDevice = loader ? reinterpret_cast<PFN_vkGetDeviceProcAddr>(
        GetProcAddress(loader, "vkGetDeviceProcAddr")) : nullptr;
    if (!getInstance || !getDevice) return false;
#else
    auto getInstance = vkGetInstanceProcAddr;
    auto getDevice = vkGetDeviceProcAddr;
#endif
    auto rc = NVSDK_NGX_VULKAN_Init_with_ProjectID(XRACK_NGX_ID, NVSDK_NGX_ENGINE_TYPE_CUSTOM,
        "XRack",data_dir,instance,physical,device,getInstance,getDevice);
    return NVSDK_NGX_SUCCEED(rc);
}

auto resource(Image image, VkFormat format, uint32_t w, uint32_t h, bool writable=false) {
    VkImageSubresourceRange range{VK_IMAGE_ASPECT_COLOR_BIT,0,1,0,1};
    return NVSDK_NGX_Create_ImageView_Resource_VK(image.view,image.image,range,format,w,h,writable);
}
} // namespace

XR_EXPORT void* xrack_dlss_start_v1(VkInstance instance, VkPhysicalDevice physical, VkDevice device,
                                    const wchar_t* data_dir, const Extensions* extensions) {
    std::lock_guard<Gate> lock(gate);
    if (!device || !physical || !instance || !data_dir || !extensions) return nullptr;
    if (clients && device != active_device) return nullptr;
    auto* state = static_cast<Context*>(std::calloc(1, sizeof(Context)));
    if (!state) return nullptr;
    state->device = device;
    state->profile = NVSDK_NGX_PerfQuality_Value_MaxQuality;
    if (!clients && (!requirements(instance,physical,data_dir,*extensions)
        || !initialize(instance,physical,device,data_dir))) {
        std::free(state);
        return nullptr;
    }
    int available = 0;
    if (NVSDK_NGX_FAILED(NVSDK_NGX_VULKAN_GetCapabilityParameters(&state->parameters))
        || NVSDK_NGX_FAILED(NVSDK_NGX_Parameter_GetI(state->parameters,
            NVSDK_NGX_Parameter_SuperSampling_Available,&available)) || !available) {
        if (state->parameters) NVSDK_NGX_VULKAN_DestroyParameters(state->parameters);
        if (!clients) NVSDK_NGX_VULKAN_Shutdown1(device);
        std::free(state);
        return nullptr;
    }
#ifdef XRACK_HAS_RR
    const auto* requested = std::getenv("XRACK_DLSS_RR");
    int rr_available = 0;
    if (requested && std::strcmp(requested, "1") == 0
        && NVSDK_NGX_SUCCEED(NVSDK_NGX_Parameter_GetI(state->parameters,
            NVSDK_NGX_Parameter_SuperSamplingDenoising_Available, &rr_available))
        && rr_available && requirements(instance, physical, data_dir, *extensions,
                                        NVSDK_NGX_Feature_RayReconstruction)) {
        NVSDK_NGX_Parameter* params = nullptr;
        if (NVSDK_NGX_SUCCEED(NVSDK_NGX_VULKAN_GetCapabilityParameters(&params))) {
            state->rr_params = params;
        }
    }
#endif
    active_device = device;
    ++clients;
    return state;
}

// An optional symbol keeps the original SR and RR frame layouts stable.
// Change the profile only on a new context before creating either feature.
XR_EXPORT int xrack_dlss_profile_v1(void* handle, uint32_t profile) {
    std::lock_guard<Gate> lock(gate);
    auto* state = static_cast<Context*>(handle);
    if (!state || state->feature) return 0;
#ifdef XRACK_HAS_RR
    if (state->rr) return 0;
#endif
    switch (profile) {
        case 0: state->profile = NVSDK_NGX_PerfQuality_Value_MaxQuality; break;
        case 1: state->profile = NVSDK_NGX_PerfQuality_Value_Balanced; break;
        case 2: state->profile = NVSDK_NGX_PerfQuality_Value_MaxPerf; break;
        default: return 0;
    }
    return 1;
}

XR_EXPORT int xrack_dlss_record_v1(void* handle,const Frame* f) {
    std::lock_guard<Gate> lock(gate);
    auto* state = static_cast<Context*>(handle);
    if (!state || !f || !f->command) return 0;
    if (!state->feature) {
        NVSDK_NGX_DLSS_Create_Params create{};
        create.Feature.InWidth=f->width;
        create.Feature.InHeight=f->height;
        create.Feature.InTargetWidth=f->out_width;
        create.Feature.InTargetHeight=f->out_height;
        create.Feature.InPerfQualityValue=state->profile;
        create.InFeatureCreateFlags=NVSDK_NGX_DLSS_Feature_Flags_IsHDR |
            NVSDK_NGX_DLSS_Feature_Flags_MVLowRes | NVSDK_NGX_DLSS_Feature_Flags_MVJittered |
            NVSDK_NGX_DLSS_Feature_Flags_AutoExposure;
        if (f->reverse) create.InFeatureCreateFlags |= NVSDK_NGX_DLSS_Feature_Flags_DepthInverted;
        auto result=NGX_VULKAN_CREATE_DLSS_EXT1(state->device,f->command,1,1,&state->feature,
            state->parameters,&create);
        if (NVSDK_NGX_FAILED(result) || !state->feature) return 0;
        state->width=f->width;
        state->height=f->height;
        state->out_width=f->out_width;
        state->out_height=f->out_height;
        state->reverse=f->reverse;
    }
    if (state->width!=f->width || state->height!=f->height || state->out_width!=f->out_width
        || state->out_height!=f->out_height || state->reverse!=f->reverse) return 0;
    auto color = resource(f->color,VK_FORMAT_R16G16B16A16_SFLOAT,f->width,f->height);
    auto depth = resource(f->depth,VK_FORMAT_R32_SFLOAT,f->width,f->height);
    auto motion = resource(f->motion,VK_FORMAT_R16G16_SFLOAT,f->width,f->height);
    auto output = resource(f->output,VK_FORMAT_R16G16B16A16_SFLOAT,f->out_width,f->out_height,true);
    NVSDK_NGX_VK_DLSS_Eval_Params eval{};
    eval.Feature.pInColor=&color;
    eval.Feature.pInOutput=&output;
    eval.pInDepth=&depth;
    eval.pInMotionVectors=&motion;
    eval.InMVScaleX=1.0f;
    eval.InMVScaleY=1.0f;
    eval.InJitterOffsetX=f->jitter_x;
    eval.InJitterOffsetY=f->jitter_y;
    eval.InPreExposure=1.0f;
    eval.InExposureScale=1.0f;
    eval.InRenderSubrectDimensions={f->width,f->height};
    eval.InReset=f->reset!=0;
    return NVSDK_NGX_SUCCEED(NGX_VULKAN_EVALUATE_DLSS_EXT(
        f->command,state->feature,state->parameters,&eval)) ? 1 : 0;
}

#ifdef XRACK_HAS_RR
// A separate entry point keeps the original Super Resolution ABI usable.
struct RayFrame {
    Frame frame;
    Image diffuse, specular, normals, distance;
    float world_to_view[16], view_to_clip[16];
};
static_assert(sizeof(RayFrame) == 296);

XR_EXPORT int xrack_rr_available_v1(void* handle) {
    std::lock_guard<Gate> lock(gate);
    return handle && static_cast<Context*>(handle)->rr_params != nullptr;
}

XR_EXPORT int xrack_rr_record_v1(void* handle, RayFrame* ray) {
    std::lock_guard<Gate> lock(gate);
    auto* state = static_cast<Context*>(handle);
    if (!state || !state->rr_params || !ray || !ray->frame.command) return 0;
    auto& f = ray->frame;
    if (!state->rr) {
        NVSDK_NGX_DLSSD_Create_Params create{};
        create.InDenoiseMode = NVSDK_NGX_DLSS_Denoise_Mode_DLUnified;
        create.InRoughnessMode = NVSDK_NGX_DLSS_Roughness_Mode_Packed;
        create.InUseHWDepth = NVSDK_NGX_DLSS_Depth_Type_HW;
        create.InWidth=f.width;
        create.InHeight=f.height;
        create.InTargetWidth=f.out_width;
        create.InTargetHeight=f.out_height;
        create.InPerfQualityValue=state->profile;
        create.InFeatureCreateFlags=NVSDK_NGX_DLSS_Feature_Flags_IsHDR |
            NVSDK_NGX_DLSS_Feature_Flags_MVLowRes | NVSDK_NGX_DLSS_Feature_Flags_MVJittered |
            NVSDK_NGX_DLSS_Feature_Flags_AutoExposure;
        if (f.reverse) create.InFeatureCreateFlags |= NVSDK_NGX_DLSS_Feature_Flags_DepthInverted;
        const auto result = NGX_VULKAN_CREATE_DLSSD_EXT1(state->device, f.command, 1, 1,
            &state->rr, state->rr_params, &create);
        if (NVSDK_NGX_FAILED(result) || !state->rr) {
            std::fprintf(stderr, "XRack NGX RR creation failed (%x)\n", unsigned(result));
            return 0;
        }
        state->width=f.width;
        state->height=f.height;
        state->out_width=f.out_width;
        state->out_height=f.out_height;
        state->reverse=f.reverse;
    }
    if (state->width!=f.width || state->height!=f.height || state->out_width!=f.out_width ||
        state->out_height!=f.out_height || state->reverse!=f.reverse) return 0;
    const auto hdr = VK_FORMAT_R16G16B16A16_SFLOAT;
    auto color = resource(f.color,hdr,f.width,f.height);
    auto depth = resource(f.depth,VK_FORMAT_R32_SFLOAT,f.width,f.height);
    auto motion = resource(f.motion,VK_FORMAT_R16G16_SFLOAT,f.width,f.height);
    auto output = resource(f.output,hdr,f.out_width,f.out_height,true);
    auto diffuse = resource(ray->diffuse,hdr,f.width,f.height);
    auto specular = resource(ray->specular,hdr,f.width,f.height);
    auto normals = resource(ray->normals,hdr,f.width,f.height);
    auto distance = resource(ray->distance,VK_FORMAT_R32_SFLOAT,f.width,f.height);
    NVSDK_NGX_VK_DLSSD_Eval_Params eval{};
    eval.pInColor=&color;
    eval.pInOutput=&output;
    eval.pInDepth=&depth;
    eval.pInMotionVectors=&motion;
    eval.pInDiffuseAlbedo=&diffuse;
    eval.pInSpecularAlbedo=&specular;
    eval.pInNormals=&normals;
    eval.pInSpecularHitDistance=&distance;
    eval.pInWorldToViewMatrix=ray->world_to_view;
    eval.pInViewToClipMatrix=ray->view_to_clip;
    eval.InMVScaleX=1.0f;
    eval.InMVScaleY=1.0f;
    eval.InJitterOffsetX=f.jitter_x;
    eval.InJitterOffsetY=f.jitter_y;
    eval.InPreExposure=1.0f;
    eval.InExposureScale=1.0f;
    eval.InRenderSubrectDimensions={f.width,f.height};
    eval.InReset=f.reset!=0;
    const auto result = NGX_VULKAN_EVALUATE_DLSSD_EXT(f.command,state->rr,state->rr_params,&eval);
    if (NVSDK_NGX_FAILED(result)) {
        std::fprintf(stderr,"XRack NGX RR evaluation failed (%x)\n", unsigned(result));
        return 0;
    }
    return 1;
}
#endif

XR_EXPORT void xrack_dlss_stop_v1(void* handle) {
    std::lock_guard<Gate> lock(gate);
    auto* state = static_cast<Context*>(handle);
    if (!state) return;
#ifdef XRACK_HAS_RR
    if (state->rr) NVSDK_NGX_VULKAN_ReleaseFeature(state->rr);
    if (state->rr_params) NVSDK_NGX_VULKAN_DestroyParameters(state->rr_params);
#endif
    if (state->feature) NVSDK_NGX_VULKAN_ReleaseFeature(state->feature);
    NVSDK_NGX_VULKAN_DestroyParameters(state->parameters);
    if (--clients == 0) {
        NVSDK_NGX_VULKAN_Shutdown1(active_device);
        active_device = VK_NULL_HANDLE;
    }
    std::free(state);
}
