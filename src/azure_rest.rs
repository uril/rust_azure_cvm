use serde_json::{json, Value};
use azure_core::auth::TokenCredential;
use anyhow::Result;

pub struct VmCreationParams<'a> {
    pub sub_id: &'a str,
    pub rg_name: &'a str,
    pub vm_name: &'a str,
    pub location: &'a str,
    pub zones: Option<Vec<String>>,
    pub vm_size: &'a str,
    pub admin_username: &'a str,
    pub ssh_key: &'a str,
    pub custom_data: Option<String>,
    pub image_urn: &'a str,
    pub nic_id: &'a str,
    pub token_credential: &'a dyn TokenCredential,
}

pub async fn create_confidential_vm_raw(params: VmCreationParams<'_>) -> Result<()> {
    // 1. Get Authentication Token
    let token_response = params.token_credential
        .get_token(&["https://management.azure.com/.default"]) 
        .await?;
    let token = token_response.token.secret();

    // 2. Resolve Image Reference (URN vs Resource ID)
    let image_ref_json = if params.image_urn.starts_with('/') {
        json!({ "id": params.image_urn })
    } else {
        let parts: Vec<&str> = params.image_urn.split(':').collect();
        if parts.len() < 4 {
            return Err(anyhow::anyhow!("Invalid Image URN. Expected 'Publisher:Offer:Sku:Version'"));
        }
        json!({
            "publisher": parts[0],
            "offer": parts[1],
            "sku": parts[2],
            "version": parts[3]
        })
    };

    // 3. Build the specific JSON body for Confidential VM
    let mut properties = json!({
        "hardwareProfile": {
            "vmSize": params.vm_size
        },
        "storageProfile": {
            "imageReference": image_ref_json,
            "osDisk": {
                "createOption": "FromImage",
                "deleteOption": "Delete",
                "managedDisk": {
                    "storageAccountType": "StandardSSD_LRS",
                    "securityProfile": {
                        "securityEncryptionType": "VMGuestStateOnly"
                    }
                }
            }
        },
        "osProfile": {
            "computerName": params.vm_name,
            "adminUsername": params.admin_username,
            "linuxConfiguration": {
                "disablePasswordAuthentication": true,
                "ssh": {
                    "publicKeys": [
                        {
                            "path": format!("/home/{}/.ssh/authorized_keys", params.admin_username),
                            "keyData": params.ssh_key
                        }
                    ]
                }
            }
        },
        "networkProfile": {
            "networkInterfaces": [
                {
                    "id": params.nic_id,
                    "properties": {
                        "primary": true
                    }
                }
            ]
        },
        "securityProfile": {
            "securityType": "ConfidentialVM",
            "uefiSettings": {
                "secureBootEnabled": true,
                "vTpmEnabled": true
            }
        }
    });

    // Inject optional custom_data if present
    if let Some(data) = params.custom_data {
        if let Some(os_profile) = properties.get_mut("osProfile") {
             if let Some(obj) = os_profile.as_object_mut() {
                 obj.insert("customData".to_string(), Value::String(data));
             }
        }
    }

    let payload = json!({
        "location": params.location,
        "properties": properties
    });

    // Inject Zones if present
    let mut final_payload = payload;
    if let Some(z) = params.zones {
         if let Some(obj) = final_payload.as_object_mut() {
             obj.insert("zones".to_string(), json!(z));
         }
    }

    // 4. Send the Request
    // API Version 2023-03-01 supports ConfidentialVM properties correctly
    let url = format!(
        "https://management.azure.com/subscriptions/{}/resourceGroups/{}/providers/Microsoft.Compute/virtualMachines/{}?api-version=2023-03-01",
        params.sub_id, params.rg_name, params.vm_name
    );

    let client = reqwest::Client::new();
    let response = client.put(&url)
        .header("Authorization", format!("Bearer {}", token))
        .header("Content-Type", "application/json")
        .json(&final_payload)
        .send()
        .await?;

    if !response.status().is_success() {
        let status = response.status();
        let error_body = response.text().await?;
        eprintln!("\n=== AZURE ERROR DETAILS (Raw REST) ===");
        eprintln!("Status: {}", status);
        eprintln!("Body: {}", error_body);
        eprintln!("======================================\n");
        return Err(anyhow::anyhow!("Raw VM Creation Failed: {}", status));
    }

    println!("Success: VM creation request accepted by Azure API.");
    Ok(())
}
